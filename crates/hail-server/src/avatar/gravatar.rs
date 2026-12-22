use std::collections::VecDeque;
use std::fmt;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hail_proto::events::EventType;
use reqwest::StatusCode;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::redirect::Policy;
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use url::{Host, Url};

use super::{AvatarError, AvatarFormat, Normalized};
use crate::config::AvatarsConfig;
use crate::store::avatars::{
    self, GravatarAnswer, GravatarClaim, GravatarCutoffs, GravatarDue, Sources,
};
use crate::store::{OrgScope, StoreError, admin_users, events};
use crate::tokens::TokenService;

pub const GRAVATAR_BASE: &str = "https://gravatar.com/avatar/";
pub const PICTURE_QUERY: &str = "s=256&d=404&r=g";
pub const TICK: Duration = Duration::from_secs(10);
pub const BATCH: usize = 20;
pub const CONCURRENT_FETCHES: usize = 4;
pub const FETCHES_PER_MINUTE: usize = 120;
pub const FRESH_FOR: time::Duration = time::Duration::hours(24);
pub const RETRY_AFTER_FAILURE: time::Duration = time::Duration::minutes(10);
pub const DEFAULT_PAUSE: time::Duration = time::Duration::minutes(1);
pub const MAX_PAUSE: time::Duration = time::Duration::hours(1);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
pub const MAX_STORED_BYTES: usize = 256 * 1024;
const WINDOW: time::Duration = time::Duration::minutes(1);
const ACCEPTED: &str = "image/jpeg, image/png, image/webp";
const USER_AGENT: &str = concat!("hail-server/", env!("CARGO_PKG_VERSION"));
const SHA256_HEX_CHARS: usize = 64;
const MAX_DETAIL_CHARS: usize = 300;

#[derive(Debug, thiserror::Error)]
pub enum UpstreamError {
    #[error("no usable system root certificate was found")]
    Roots,
    #[error("cannot configure TLS: {0}")]
    Tls(String),
    #[error("cannot create the HTTP client: {0}")]
    Client(String),
    #[error("the Gravatar address is invalid")]
    Base,
    #[error("a local upstream must be an http URL on a loopback address")]
    NotLocal,
}

#[derive(Clone)]
pub struct Upstream {
    client: reqwest::Client,
    base: Url,
}

impl fmt::Debug for Upstream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Upstream")
            .field("base", &self.base.as_str())
            .finish_non_exhaustive()
    }
}

fn tls_config(roots: rustls::RootCertStore) -> Result<rustls::ClientConfig, UpstreamError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| UpstreamError::Tls(error.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

fn system_roots() -> Result<rustls::RootCertStore, UpstreamError> {
    let native = rustls_native_certs::load_native_certs();
    if !native.errors.is_empty() {
        tracing::warn!(
            errors = native.errors.len(),
            "some system root certificates could not be loaded"
        );
    }
    let mut roots = rustls::RootCertStore::empty();
    let (_, ignored) = roots.add_parsable_certificates(native.certs);
    if ignored > 0 {
        tracing::debug!(ignored, "ignored unparsable system root certificates");
    }
    if roots.is_empty() {
        return Err(UpstreamError::Roots);
    }
    Ok(roots)
}

fn client_builder(timeout: Duration, tls: rustls::ClientConfig) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .redirect(Policy::none())
        .connect_timeout(timeout)
        .timeout(timeout)
        .user_agent(USER_AGENT)
}

fn is_loopback(base: &Url) -> bool {
    match base.host() {
        Some(Host::Ipv4(address)) => IpAddr::V4(address).is_loopback(),
        Some(Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
        _ => false,
    }
}

fn is_email_sha256(hash: &str) -> bool {
    hash.len() == SHA256_HEX_CHARS
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn picture_url(base: &Url, hash: &str) -> Option<Url> {
    if !is_email_sha256(hash) {
        return None;
    }
    let mut url = base.join(hash).ok()?;
    url.set_query(Some(PICTURE_QUERY));
    Some(url)
}

impl Upstream {
    pub fn gravatar() -> Result<Upstream, UpstreamError> {
        let client = client_builder(REQUEST_TIMEOUT, tls_config(system_roots()?)?)
            .https_only(true)
            .build()
            .map_err(|error| UpstreamError::Client(error.without_url().to_string()))?;
        let base = Url::parse(GRAVATAR_BASE).map_err(|_| UpstreamError::Base)?;
        Ok(Upstream { client, base })
    }

    #[doc(hidden)]
    pub fn local(base: Url, timeout: Duration) -> Result<Upstream, UpstreamError> {
        if base.scheme() != "http" || !is_loopback(&base) {
            return Err(UpstreamError::NotLocal);
        }
        let client = client_builder(timeout, tls_config(rustls::RootCertStore::empty())?)
            .no_proxy()
            .build()
            .map_err(|error| UpstreamError::Client(error.without_url().to_string()))?;
        Ok(Upstream { client, base })
    }

    async fn fetch(&self, url: Url) -> Fetched {
        let request = self
            .client
            .get(url.clone())
            .header(header::ACCEPT, HeaderValue::from_static(ACCEPTED));
        let mut response = match request.send().await {
            Ok(response) => response,
            Err(error) => return Fetched::Failed(Failure::of(error, &url)),
        };
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Fetched::Absent;
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Fetched::Limited(pause_of(response.headers()));
        }
        if status.is_server_error() {
            return Fetched::Failed(Failure::Server(status.as_u16()));
        }
        if status != StatusCode::OK {
            return Fetched::Refused(Refusal::Status(status.as_u16()));
        }
        let Some(format) = super::declared(response.headers()) else {
            return Fetched::Refused(Refusal::ContentType);
        };
        let announced = response.content_length().unwrap_or(0);
        if usize::try_from(announced).map_or(true, |length| length > MAX_RESPONSE_BYTES) {
            return Fetched::Refused(Refusal::TooLarge);
        }
        let mut bytes = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                        return Fetched::Refused(Refusal::TooLarge);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => return Fetched::Failed(Failure::of(error, &url)),
            }
        }
        Fetched::Picture { bytes, format }
    }
}

fn pause_of(headers: &HeaderMap) -> time::Duration {
    let Some(value) = headers
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
    else {
        return DEFAULT_PAUSE;
    };
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return DEFAULT_PAUSE;
    }
    let seconds = value.parse::<u64>().unwrap_or(u64::MAX);
    time::Duration::seconds(i64::try_from(seconds).unwrap_or(i64::MAX)).min(MAX_PAUSE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Refusal {
    #[error("the answer had status {0}")]
    Status(u16),
    #[error("the answer is not a PNG, JPEG or WebP picture")]
    ContentType,
    #[error("the answer is larger than {MAX_RESPONSE_BYTES} bytes")]
    TooLarge,
    #[error("{0}")]
    Picture(AvatarError),
    #[error("the normalised picture is larger than {MAX_STORED_BYTES} bytes")]
    Stored,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Failure {
    #[error("{0}")]
    Transport(String),
    #[error("the answer had status {0}")]
    Server(u16),
    #[error("{0}")]
    Processing(AvatarError),
}

impl Failure {
    fn of(error: reqwest::Error, url: &Url) -> Failure {
        Failure::Transport(transport_detail(error, url))
    }
}

fn transport_detail(error: reqwest::Error, url: &Url) -> String {
    let error = error.without_url();
    let kind = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "connection failed"
    } else {
        "request failed"
    };
    let mut detail = kind.to_owned();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        let text = cause.to_string();
        if !detail.contains(&text) {
            detail.push_str(": ");
            detail.push_str(&text);
        }
        source = cause.source();
    }
    let mut detail = detail.replace(url.as_str(), "<url>");
    if let Some(hash) = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        && !hash.is_empty()
    {
        detail = detail.replace(hash, "<hash>");
    }
    if detail.chars().count() > MAX_DETAIL_CHARS {
        detail = detail.chars().take(MAX_DETAIL_CHARS).collect();
    }
    detail
}

enum Fetched {
    Picture {
        bytes: Vec<u8>,
        format: AvatarFormat,
    },
    Absent,
    Refused(Refusal),
    Failed(Failure),
    Limited(time::Duration),
}

enum Resolved {
    Picture(Normalized),
    Absent,
    Refused(Refusal),
    Failed(Failure),
    Limited(time::Duration),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Stored,
    Absent,
    Refused,
    Failed(String),
    Limited,
    Skipped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pass {
    pub stored: usize,
    pub absent: usize,
    pub refused: usize,
    pub failed: usize,
    pub limited: usize,
    pub skipped: usize,
    pub first_failure: Option<String>,
}

impl Pass {
    fn count(&mut self, outcome: Outcome) {
        let counter = match outcome {
            Outcome::Stored => &mut self.stored,
            Outcome::Absent => &mut self.absent,
            Outcome::Refused => &mut self.refused,
            Outcome::Failed(reason) => {
                self.first_failure.get_or_insert(reason);
                &mut self.failed
            }
            Outcome::Limited => &mut self.limited,
            Outcome::Skipped => &mut self.skipped,
        };
        *counter += 1;
    }

    pub fn fetched(&self) -> usize {
        self.stored + self.absent + self.refused + self.failed + self.limited
    }
}

#[derive(Debug, Default)]
struct Budget {
    sent: VecDeque<OffsetDateTime>,
    paused_until: Option<OffsetDateTime>,
}

impl Budget {
    fn available(&mut self, now: OffsetDateTime) -> usize {
        if self.paused_until.is_some_and(|until| now < until) {
            return 0;
        }
        while self.sent.front().is_some_and(|sent| *sent <= now - WINDOW) {
            self.sent.pop_front();
        }
        FETCHES_PER_MINUTE.saturating_sub(self.sent.len())
    }

    fn take(&mut self, now: OffsetDateTime) -> bool {
        if self.available(now) == 0 {
            return false;
        }
        self.sent.push_back(now);
        true
    }

    fn pause(&mut self, until: OffsetDateTime) {
        self.paused_until = Some(
            self.paused_until
                .map_or(until, |paused_until| paused_until.max(until)),
        );
    }
}

fn cutoffs(now: OffsetDateTime) -> GravatarCutoffs {
    GravatarCutoffs {
        retry_failed_until: now - RETRY_AFTER_FAILURE,
        refresh_checked_until: now - FRESH_FOR,
    }
}

struct Inner {
    tokens: TokenService,
    upstream: Upstream,
    fetches: Semaphore,
    processing: Semaphore,
    budget: Mutex<Budget>,
}

#[derive(Clone)]
pub struct GravatarResolver {
    inner: Arc<Inner>,
}

impl fmt::Debug for GravatarResolver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GravatarResolver")
            .field("upstream", &self.inner.upstream)
            .finish_non_exhaustive()
    }
}

pub fn resolver(
    config: &AvatarsConfig,
    tokens: &TokenService,
) -> Result<Option<GravatarResolver>, UpstreamError> {
    if !config.gravatar {
        return Ok(None);
    }
    Ok(Some(GravatarResolver::new(
        tokens.clone(),
        Upstream::gravatar()?,
    )))
}

impl GravatarResolver {
    pub fn new(tokens: TokenService, upstream: Upstream) -> GravatarResolver {
        GravatarResolver {
            inner: Arc::new(Inner {
                tokens,
                upstream,
                fetches: Semaphore::new(CONCURRENT_FETCHES),
                processing: Semaphore::new(1),
                budget: Mutex::new(Budget::default()),
            }),
        }
    }

    pub async fn run(self) {
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            match self.pass().await {
                Ok(pass) if pass.failed > 0 => tracing::warn!(
                    failed = pass.failed,
                    stored = pass.stored,
                    absent = pass.absent,
                    first_failure = pass.first_failure.as_deref().unwrap_or_default(),
                    "some Gravatar fetches failed and are retried in 10 minutes"
                ),
                Ok(pass) => tracing::debug!(
                    stored = pass.stored,
                    absent = pass.absent,
                    refused = pass.refused,
                    limited = pass.limited,
                    skipped = pass.skipped,
                    "Gravatar pass finished"
                ),
                Err(error) => tracing::warn!(%error, "the Gravatar pass failed"),
            }
        }
    }

    fn budget(&self) -> MutexGuard<'_, Budget> {
        self.inner
            .budget
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn pass(&self) -> Result<Pass, StoreError> {
        let now = self.inner.tokens.now();
        let room = self.budget().available(now).min(BATCH);
        if room == 0 {
            return Ok(Pass::default());
        }
        let scope = match self.inner.tokens.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => return Ok(Pass::default()),
            Err(error) => return Err(error),
        };
        let limit = i64::try_from(room).unwrap_or(i64::MAX);
        let due =
            avatars::gravatar_due(self.inner.tokens.pool(), &scope, &cutoffs(now), limit).await?;
        let mut tasks = JoinSet::new();
        for candidate in due {
            let resolver = self.clone();
            let scope = scope.clone();
            tasks.spawn(async move { resolver.resolve(&scope, candidate).await });
        }
        let mut pass = Pass::default();
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(outcome) => pass.count(outcome),
                Err(error) => {
                    tracing::error!(%error, "a Gravatar fetch ended abnormally");
                    pass.count(Outcome::Failed("the fetch ended abnormally".to_owned()));
                }
            }
        }
        Ok(pass)
    }

    async fn resolve(&self, scope: &OrgScope, due: GravatarDue) -> Outcome {
        let user_id = due.user_id;
        match self.attempt(scope, due).await {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(%user_id, %error, "a Gravatar answer could not be stored");
                Outcome::Failed("the answer could not be stored".to_owned())
            }
        }
    }

    async fn attempt(&self, scope: &OrgScope, due: GravatarDue) -> Result<Outcome, StoreError> {
        let Ok(_permit) = self.inner.fetches.acquire().await else {
            return Ok(Outcome::Skipped);
        };
        let now = self.inner.tokens.now();
        if !self.budget().take(now) {
            return Ok(Outcome::Skipped);
        }
        let pool = self.inner.tokens.pool();
        let Some(claim) = avatars::claim_gravatar(pool, scope, due, &cutoffs(now), now).await?
        else {
            return Ok(Outcome::Skipped);
        };
        let user_id = claim.user_id;
        let Some(url) = picture_url(&self.inner.upstream.base, &claim.email_sha256) else {
            tracing::error!(%user_id, "a stored e-mail hash is not a SHA-256 value");
            return Ok(Outcome::Failed(
                "a stored e-mail hash is not a SHA-256 value".to_owned(),
            ));
        };
        let resolved = match self.inner.upstream.fetch(url).await {
            Fetched::Picture { bytes, format } => self.normalized(bytes, format).await,
            Fetched::Absent => Resolved::Absent,
            Fetched::Refused(refusal) => Resolved::Refused(refusal),
            Fetched::Failed(failure) => Resolved::Failed(failure),
            Fetched::Limited(pause) => Resolved::Limited(pause),
        };
        let written = match &resolved {
            Resolved::Picture(image) => {
                let answer = GravatarAnswer::Picture {
                    image: image.jpeg(),
                    digest: image.digest(),
                };
                self.record(scope, &claim, answer).await?
            }
            Resolved::Absent => self.record(scope, &claim, GravatarAnswer::Absent).await?,
            Resolved::Refused(_) => self.record(scope, &claim, GravatarAnswer::Refused).await?,
            Resolved::Failed(_) => self.record(scope, &claim, GravatarAnswer::Failed).await?,
            Resolved::Limited(_) => true,
        };
        if !written {
            tracing::debug!(%user_id, "the Gravatar claim was taken over, dropping the answer");
            return Ok(Outcome::Skipped);
        }
        match resolved {
            Resolved::Picture(image) => {
                tracing::debug!(%user_id, bytes = image.size(), "stored a Gravatar picture");
                Ok(Outcome::Stored)
            }
            Resolved::Absent => {
                tracing::debug!(%user_id, "the user has no Gravatar picture");
                Ok(Outcome::Absent)
            }
            Resolved::Refused(refusal) => {
                tracing::info!(
                    %user_id,
                    reason = %refusal,
                    "refused the Gravatar answer, keeping what is stored and checking again in a day"
                );
                Ok(Outcome::Refused)
            }
            Resolved::Failed(failure) => {
                tracing::debug!(%user_id, reason = %failure, "the Gravatar fetch failed");
                Ok(Outcome::Failed(failure.to_string()))
            }
            Resolved::Limited(pause) => {
                let until = self.inner.tokens.now() + pause;
                self.budget().pause(until);
                tracing::warn!(
                    pause_secs = pause.whole_seconds(),
                    "Gravatar refused a request as too many, pausing every fetch"
                );
                Ok(Outcome::Limited)
            }
        }
    }

    async fn normalized(&self, bytes: Vec<u8>, format: AvatarFormat) -> Resolved {
        let Ok(_slot) = self.inner.processing.acquire().await else {
            return Resolved::Failed(Failure::Processing(AvatarError::Busy));
        };
        match super::normalize(bytes, format).await {
            Ok(image) if image.size() <= MAX_STORED_BYTES => Resolved::Picture(image),
            Ok(_) => Resolved::Refused(Refusal::Stored),
            Err(error @ (AvatarError::Busy | AvatarError::Timeout | AvatarError::Failed)) => {
                Resolved::Failed(Failure::Processing(error))
            }
            Err(error) => Resolved::Refused(Refusal::Picture(error)),
        }
    }

    async fn record(
        &self,
        scope: &OrgScope,
        claim: &GravatarClaim,
        answer: GravatarAnswer<'_>,
    ) -> Result<bool, StoreError> {
        let now = self.inner.tokens.now();
        let mut tx = self.inner.tokens.pool().begin().await?;
        if admin_users::lock_no_key_update(&mut tx, scope, claim.user_id)
            .await?
            .is_none()
        {
            tx.rollback().await?;
            return Ok(false);
        }
        let sources = Sources::UploadsThenGravatar;
        let before = avatars::tag_for_user(&mut *tx, scope, claim.user_id, sources).await?;
        if !avatars::record_gravatar(&mut tx, scope, claim, answer, now).await? {
            tx.rollback().await?;
            return Ok(false);
        }
        let after = avatars::tag_for_user(&mut *tx, scope, claim.user_id, sources).await?;
        if before != after {
            events::users_changed(&mut tx, scope, EventType::ProfileChanged, &[claim.user_id])
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(header::HeaderName, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(name.clone(), HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn retry_after_is_honoured_in_seconds_and_capped_at_an_hour() {
        let cases = [
            (Some("120"), time::Duration::seconds(120)),
            (Some(" 0 "), time::Duration::ZERO),
            (Some("3600"), MAX_PAUSE),
            (Some("99999999999999999999"), MAX_PAUSE),
            (Some("18446744073709551615"), MAX_PAUSE),
            (Some("Wed, 21 Oct 2015 07:28:00 GMT"), DEFAULT_PAUSE),
            (Some("-5"), DEFAULT_PAUSE),
            (None, DEFAULT_PAUSE),
        ];
        for (value, expected) in cases {
            let map = match value {
                Some(value) => {
                    let mut map = HeaderMap::new();
                    map.insert(header::RETRY_AFTER, HeaderValue::from_str(value).unwrap());
                    map
                }
                None => HeaderMap::new(),
            };
            assert_eq!(pause_of(&map), expected, "{value:?}");
        }
    }

    #[test]
    fn the_budget_admits_a_minute_worth_and_a_pause_admits_nothing() {
        let start = OffsetDateTime::UNIX_EPOCH;
        let mut budget = Budget::default();
        for _ in 0..FETCHES_PER_MINUTE {
            assert!(budget.take(start));
        }
        assert!(!budget.take(start + time::Duration::seconds(59)));
        assert_eq!(budget.available(start + WINDOW), FETCHES_PER_MINUTE);
        budget.pause(start + time::Duration::hours(2));
        budget.pause(start + WINDOW + time::Duration::seconds(1));
        assert_eq!(budget.available(start + time::Duration::hours(1)), 0);
        assert!(!budget.take(start + time::Duration::hours(1)));
        assert_eq!(
            budget.available(start + time::Duration::hours(2)),
            FETCHES_PER_MINUTE
        );
    }

    #[test]
    fn the_request_goes_to_the_fixed_host_with_a_hex_hash_only() {
        let base = Url::parse(GRAVATAR_BASE).unwrap();
        let hash = "b5fc85e55755f9e0d030a10ab4429b6b2944855f9a0d60077fe832becbc41d72";
        assert_eq!(
            picture_url(&base, hash).unwrap().as_str(),
            format!("https://gravatar.com/avatar/{hash}?s=256&d=404&r=g")
        );
        for bad in [
            "",
            &hash[1..],
            &hash.to_uppercase(),
            "../../../../evil.example/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "//evil.example/b5fc85e55755f9e0d030a10ab4429b6b2944855f9a0d60077fe8",
        ] {
            assert!(picture_url(&base, bad).is_none(), "{bad}");
        }
        for base in [
            "https://127.0.0.1/avatar/",
            "http://gravatar.com/avatar/",
            "http://10.0.0.1/avatar/",
            "http://localhost.evil.example/avatar/",
        ] {
            let refused = Upstream::local(base.parse().unwrap(), REQUEST_TIMEOUT);
            assert!(matches!(refused, Err(UpstreamError::NotLocal)), "{base}");
        }
        assert!(
            Upstream::local("http://[::1]:9/avatar/".parse().unwrap(), REQUEST_TIMEOUT).is_ok()
        );
    }

    #[test]
    fn only_one_png_jpeg_or_webp_content_type_is_a_picture() {
        let cases = [
            (
                vec![(header::CONTENT_TYPE, "image/png")],
                Some(AvatarFormat::Png),
            ),
            (
                vec![(header::CONTENT_TYPE, "image/jpeg; charset=binary")],
                Some(AvatarFormat::Jpeg),
            ),
            (
                vec![(header::CONTENT_TYPE, "IMAGE/WEBP")],
                Some(AvatarFormat::WebP),
            ),
            (vec![(header::CONTENT_TYPE, "image/gif")], None),
            (vec![(header::CONTENT_TYPE, "image/svg+xml")], None),
            (vec![(header::CONTENT_TYPE, "text/html")], None),
            (
                vec![
                    (header::CONTENT_TYPE, "image/png"),
                    (header::CONTENT_TYPE, "image/png"),
                ],
                None,
            ),
            (vec![], None),
        ];
        for (pairs, expected) in cases {
            assert_eq!(
                super::super::declared(&headers(&pairs)),
                expected,
                "{pairs:?}"
            );
        }
    }
}
