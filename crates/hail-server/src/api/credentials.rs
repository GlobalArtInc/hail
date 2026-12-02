use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use hail_proto::credentials::CredentialsResponse;
use hail_proto::profile::CredentialMode;
use serde_json::{Map, Value, json};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::BodyReaders;
use crate::auth::{self, AuthContext, problem};
use crate::config::CredentialsConfig;
use crate::http::{self, BodyError};
use crate::profile::{self, PolicyLayers, ProfileInputs, ProfileSettings};
use crate::secrets::{PURPOSE_SIP_ACCOUNT, SecretError, SecretRef, SecretStore};
use crate::store::StoreError;
use crate::store::assignments::{self, CredentialAccount};
use crate::store::audit::{self, NewAuditEvent};
use crate::tokens::TokenService;

pub const STORE_TIMEOUT: Duration = Duration::from_secs(5);
const WINDOW: Duration = Duration::from_secs(60);
const CAPACITY: usize = 10_000;
const MAX_BODY_BYTES: usize = 1024;
const JSON: &str = "application/json";
const DELIVERED_ACTION: &str = "credentials_delivered";
const DENIED_ACTION: &str = "credentials_denied";
const UNREADABLE_PASSWORD: &str = "the password of an account cannot be read";
const MAX_ESCAPE_BYTES: usize = 6;
const ENVELOPE_BYTES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    ConsoleSession,
    RateLimited,
    InvalidRequest,
    AccountNotFound,
    ModeUnsupported,
    NoCredentials,
    AccountUnusable,
    SecretFailed,
    Unavailable,
    AuditFailed,
    Internal,
}

const REASONS: [Reason; 11] = [
    Reason::ConsoleSession,
    Reason::RateLimited,
    Reason::InvalidRequest,
    Reason::AccountNotFound,
    Reason::ModeUnsupported,
    Reason::NoCredentials,
    Reason::AccountUnusable,
    Reason::SecretFailed,
    Reason::Unavailable,
    Reason::AuditFailed,
    Reason::Internal,
];

impl Reason {
    fn label(self) -> &'static str {
        match self {
            Reason::ConsoleSession => "console_session",
            Reason::RateLimited => "rate_limited",
            Reason::InvalidRequest => "invalid_request",
            Reason::AccountNotFound => "account_not_found",
            Reason::ModeUnsupported => "credential_mode_unsupported",
            Reason::NoCredentials => "no_credentials",
            Reason::AccountUnusable => "account_unusable",
            Reason::SecretFailed => "secret_failed",
            Reason::Unavailable => "unavailable",
            Reason::AuditFailed => "audit_failed",
            Reason::Internal => "internal",
        }
    }
}

#[derive(Debug)]
pub struct CredentialsMetrics {
    delivered: AtomicU64,
    refused: [AtomicU64; REASONS.len()],
    unaudited_denials: AtomicU64,
}

impl CredentialsMetrics {
    fn new() -> CredentialsMetrics {
        CredentialsMetrics {
            delivered: AtomicU64::new(0),
            refused: std::array::from_fn(|_| AtomicU64::new(0)),
            unaudited_denials: AtomicU64::new(0),
        }
    }

    fn refused(&self, reason: Reason) {
        self.refused[reason as usize].fetch_add(1, Ordering::Relaxed);
    }

    pub fn render(&self) -> Vec<u8> {
        let mut text = String::from(
            "# HELP hail_credentials_delivered_total SIP credentials delivered to devices\n\
             # TYPE hail_credentials_delivered_total counter\n",
        );
        text.push_str(&format!(
            "hail_credentials_delivered_total {}\n",
            self.delivered.load(Ordering::Relaxed)
        ));
        text.push_str(
            "# HELP hail_credentials_refused_total Credential requests answered without credentials, by reason\n\
             # TYPE hail_credentials_refused_total counter\n",
        );
        for reason in REASONS {
            text.push_str(&format!(
                "hail_credentials_refused_total{{reason=\"{}\"}} {}\n",
                reason.label(),
                self.refused[reason as usize].load(Ordering::Relaxed)
            ));
        }
        text.push_str(
            "# HELP hail_credentials_unaudited_denials_total Refused credential requests left out of the audit log by its rate limit\n\
             # TYPE hail_credentials_unaudited_denials_total counter\n",
        );
        text.push_str(&format!(
            "hail_credentials_unaudited_denials_total {}\n",
            self.unaudited_denials.load(Ordering::Relaxed)
        ));
        text.into_bytes()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Admission {
    Allow,
    Limit { retry_after_secs: u64 },
}

#[derive(Debug, Clone, Copy)]
struct Window {
    started: Instant,
    count: u32,
}

impl Window {
    fn retry_after_secs(&self, now: Instant) -> u64 {
        let remaining = WINDOW.saturating_sub(now.duration_since(self.started));
        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        seconds.max(1)
    }
}

#[derive(Debug)]
struct Windows {
    capacity: usize,
    entries: HashMap<Uuid, Window>,
}

impl Windows {
    fn new(capacity: usize) -> Windows {
        Windows {
            capacity: capacity.max(1),
            entries: HashMap::new(),
        }
    }

    fn current(&mut self, key: Uuid, now: Instant) -> &mut Window {
        if !self.entries.contains_key(&key) && self.entries.len() >= self.capacity {
            self.entries
                .retain(|_, window| now.duration_since(window.started) < WINDOW);
            if self.entries.len() >= self.capacity
                && let Some(oldest) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, window)| window.started)
                    .map(|(key, _)| *key)
            {
                self.entries.remove(&oldest);
            }
        }
        let window = self.entries.entry(key).or_insert(Window {
            started: now,
            count: 0,
        });
        if now.duration_since(window.started) >= WINDOW {
            *window = Window {
                started: now,
                count: 0,
            };
        }
        window
    }
}

#[derive(Debug)]
struct Counts {
    sessions: Windows,
    users: Windows,
    denials: Windows,
}

#[derive(Debug)]
struct Limiter {
    per_session: u32,
    per_user: u32,
    audited_denials: u32,
    counts: Mutex<Counts>,
}

impl Limiter {
    fn new(config: &CredentialsConfig, capacity: usize) -> Limiter {
        Limiter {
            per_session: config.per_minute.max(1),
            per_user: config.per_user_per_minute.max(1),
            audited_denials: config.audited_denials_per_minute.max(1),
            counts: Mutex::new(Counts {
                sessions: Windows::new(capacity),
                users: Windows::new(capacity),
                denials: Windows::new(capacity),
            }),
        }
    }

    fn admit(&self, session_id: Uuid, user_id: Uuid, now: Instant) -> Admission {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let Counts {
            sessions, users, ..
        } = &mut *counts;
        let by_session = sessions.current(session_id, now);
        let by_user = users.current(user_id, now);
        let mut wait = None;
        if by_session.count >= self.per_session {
            wait = Some(by_session.retry_after_secs(now));
        }
        if by_user.count >= self.per_user {
            wait = wait.max(Some(by_user.retry_after_secs(now)));
        }
        if let Some(retry_after_secs) = wait {
            return Admission::Limit { retry_after_secs };
        }
        by_session.count += 1;
        by_user.count += 1;
        Admission::Allow
    }

    fn audit_denial(&self, session_id: Uuid, now: Instant) -> bool {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let window = counts.denials.current(session_id, now);
        if window.count >= self.audited_denials {
            return false;
        }
        window.count += 1;
        true
    }
}

#[derive(Clone)]
pub struct CredentialsApi {
    limiter: Arc<Limiter>,
    metrics: Arc<CredentialsMetrics>,
}

impl CredentialsApi {
    pub fn new(config: &CredentialsConfig) -> CredentialsApi {
        CredentialsApi {
            limiter: Arc::new(Limiter::new(config, CAPACITY)),
            metrics: Arc::new(CredentialsMetrics::new()),
        }
    }

    pub fn metrics(&self) -> Arc<CredentialsMetrics> {
        self.metrics.clone()
    }
}

#[derive(Clone)]
pub(super) struct CredentialsState {
    pub(super) tokens: TokenService,
    pub(super) settings: Arc<ProfileSettings>,
    pub(super) api: CredentialsApi,
}

#[derive(Debug)]
enum Refusal {
    Console,
    Limited {
        retry_after_secs: u64,
    },
    Request {
        status: StatusCode,
        code: &'static str,
        title: &'static str,
    },
    NotFound {
        account: Option<Uuid>,
        cause: &'static str,
    },
    Mode {
        account: Uuid,
    },
    NoCredentials {
        account: Uuid,
    },
    Unusable {
        account: Uuid,
    },
    SecretFailed,
    Unavailable,
    AuditFailed,
    Internal,
}

impl Refusal {
    fn reason(&self) -> Reason {
        match self {
            Refusal::Console => Reason::ConsoleSession,
            Refusal::Limited { .. } => Reason::RateLimited,
            Refusal::Request { .. } => Reason::InvalidRequest,
            Refusal::NotFound { .. } => Reason::AccountNotFound,
            Refusal::Mode { .. } => Reason::ModeUnsupported,
            Refusal::NoCredentials { .. } => Reason::NoCredentials,
            Refusal::Unusable { .. } => Reason::AccountUnusable,
            Refusal::SecretFailed => Reason::SecretFailed,
            Refusal::Unavailable => Reason::Unavailable,
            Refusal::AuditFailed => Reason::AuditFailed,
            Refusal::Internal => Reason::Internal,
        }
    }

    fn denial(&self) -> Option<(Option<Uuid>, &'static str)> {
        match self {
            Refusal::Console => Some((None, Reason::ConsoleSession.label())),
            Refusal::NotFound { account, cause } => Some((*account, *cause)),
            Refusal::Mode { account } => Some((Some(*account), Reason::ModeUnsupported.label())),
            Refusal::NoCredentials { account } => {
                Some((Some(*account), Reason::NoCredentials.label()))
            }
            Refusal::Unusable { account } => {
                Some((Some(*account), Reason::AccountUnusable.label()))
            }
            _ => None,
        }
    }

    fn response(&self) -> Response {
        match self {
            Refusal::Console => problem(
                StatusCode::FORBIDDEN,
                "console_forbidden",
                "Console sessions cannot receive SIP credentials",
            ),
            Refusal::Limited { retry_after_secs } => {
                let mut response = problem(
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limited",
                    "Too many credential requests, retry later",
                );
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(*retry_after_secs));
                response
            }
            Refusal::Request {
                status,
                code,
                title,
            } => problem(*status, code, title),
            Refusal::NotFound { .. } => problem(
                StatusCode::NOT_FOUND,
                "account_not_found",
                "The account was not found",
            ),
            Refusal::Mode { .. } => problem(
                StatusCode::CONFLICT,
                "credential_mode_unsupported",
                "This server cannot deliver credentials in the account's credential mode yet",
            ),
            Refusal::NoCredentials { .. } => problem(
                StatusCode::CONFLICT,
                "no_credentials",
                "The account has no stored password",
            ),
            Refusal::Unusable { .. } => problem(
                StatusCode::CONFLICT,
                "account_unusable",
                "The account settings cannot be used",
            ),
            Refusal::SecretFailed | Refusal::Internal => problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The server failed to process the request",
            ),
            Refusal::Unavailable | Refusal::AuditFailed => auth::unavailable(),
        }
    }
}

fn invalid_request(status: StatusCode, code: &'static str, title: &'static str) -> Refusal {
    Refusal::Request {
        status,
        code,
        title,
    }
}

pub(super) async fn deliver(
    State(state): State<CredentialsState>,
    context: AuthContext,
    Extension(readers): Extension<BodyReaders>,
    secrets: Option<Extension<Arc<dyn SecretStore>>>,
    id: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let secrets = secrets.map(|Extension(secrets)| secrets);
    match attempt(&state, &context, &readers, secrets.as_deref(), id, request).await {
        Ok(response) => {
            state.api.metrics.delivered.fetch_add(1, Ordering::Relaxed);
            response
        }
        Err(refusal) => {
            state.api.metrics.refused(refusal.reason());
            if let Some((account, cause)) = refusal.denial() {
                record_denial(&state, &context, account, cause).await;
            }
            refusal.response()
        }
    }
}

async fn attempt(
    state: &CredentialsState,
    context: &AuthContext,
    readers: &BodyReaders,
    secrets: Option<&dyn SecretStore>,
    id: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, Refusal> {
    let device_id = match context.device_id() {
        Some(device_id) if context.client_id().has_device() => device_id,
        _ => return Err(Refusal::Console),
    };
    let admission =
        state
            .api
            .limiter
            .admit(context.session_id(), context.user_id(), Instant::now());
    if let Admission::Limit { retry_after_secs } = admission {
        return Err(Refusal::Limited { retry_after_secs });
    }
    empty_body(readers, request).await?;
    let account_id = account_id(id).ok_or(Refusal::NotFound {
        account: None,
        cause: "invalid_account_id",
    })?;
    let found = assignments::credential_account(
        state.tokens.pool(),
        context.scope(),
        context.user_id(),
        account_id,
    )
    .await
    .map_err(|error| store_failure(&error))?;
    let found = match found {
        None => {
            return Err(Refusal::NotFound {
                account: Some(account_id),
                cause: "account_not_found",
            });
        }
        Some(found) if !found.assigned => {
            return Err(Refusal::NotFound {
                account: Some(account_id),
                cause: "not_assigned",
            });
        }
        Some(found) => found,
    };
    if found.account.credential_mode != CredentialMode::Static {
        return Err(Refusal::Mode {
            account: account_id,
        });
    }
    let Some(reference) = found.secret_ref.as_deref() else {
        return Err(Refusal::NoCredentials {
            account: account_id,
        });
    };
    let Some(auth_user) = usable(&state.settings, &found) else {
        tracing::warn!(%account_id, "an account cannot be used, so its credentials are not delivered");
        return Err(Refusal::Unusable {
            account: account_id,
        });
    };
    let Ok(reference) = SecretRef::from_str(reference) else {
        tracing::error!(%account_id, reason = "malformed_reference", "{UNREADABLE_PASSWORD}");
        return Err(Refusal::SecretFailed);
    };
    let Some(secrets) = secrets else {
        tracing::error!("credential delivery has no secret store");
        return Err(Refusal::Internal);
    };
    let password = read_password(secrets, context, &reference, account_id).await?;
    let mut body = encode(
        CredentialsResponse {
            account_id: account_id.to_string(),
            mode: CredentialMode::Static,
            auth_user,
            password,
            realm: None,
            expires_at: None,
        },
        account_id,
    )?;
    record_delivery(state, context, device_id, account_id).await?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
        std::mem::take(&mut *body),
    )
        .into_response())
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(JSON))
}

async fn empty_body(readers: &BodyReaders, request: Request) -> Result<(), Refusal> {
    let (parts, body) = request.into_parts();
    let bytes = match http::read_body(&readers.0, body, MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(BodyError::Busy) => return Err(Refusal::Unavailable),
        Err(BodyError::Timeout) => {
            return Err(invalid_request(
                StatusCode::REQUEST_TIMEOUT,
                "body_timeout",
                "The request body was not received in time",
            ));
        }
        Err(BodyError::Unreadable) => {
            return Err(invalid_request(
                StatusCode::PAYLOAD_TOO_LARGE,
                "body_too_large",
                "The request body is too large or unreadable",
            ));
        }
    };
    if bytes.is_empty() {
        return Ok(());
    }
    if !is_json(&parts.headers) {
        return Err(invalid_request(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "The request body must be application/json",
        ));
    }
    match serde_json::from_slice::<Map<String, Value>>(&bytes) {
        Ok(members) if members.is_empty() => Ok(()),
        _ => Err(invalid_request(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "The request body must be empty or an empty JSON object",
        )),
    }
}

fn account_id(path: Result<Path<String>, PathRejection>) -> Option<Uuid> {
    let Path(text) = path.ok()?;
    if text.len() != uuid::fmt::Hyphenated::LENGTH {
        return None;
    }
    Uuid::try_parse(&text).ok()
}

fn store_failure(error: &StoreError) -> Refusal {
    tracing::error!(%error, "credential request failed");
    match error {
        StoreError::Unavailable(_) => Refusal::Unavailable,
        _ => Refusal::Internal,
    }
}

fn auth_user(configured: Option<&str>, aor: &str) -> Option<String> {
    if let Some(name) = configured.filter(|name| !name.is_empty()) {
        return Some(name.to_owned());
    }
    let (scheme, rest) = aor.split_once(':')?;
    if !(scheme.eq_ignore_ascii_case("sip") || scheme.eq_ignore_ascii_case("sips")) {
        return None;
    }
    let (user, _) = rest.rsplit_once('@')?;
    (!user.is_empty()).then(|| user.to_owned())
}

fn usable(settings: &ProfileSettings, found: &CredentialAccount) -> Option<String> {
    let inputs = ProfileInputs {
        organisation_name: String::new(),
        layers: PolicyLayers::default(),
        accounts: vec![found.account.clone()],
    };
    if !profile::assemble(settings, &inputs)
        .unusable_accounts
        .is_empty()
    {
        return None;
    }
    auth_user(found.account.auth_user.as_deref(), &found.account.aor)
}

fn secret_failure(account_id: Uuid, error: &SecretError) -> Refusal {
    match error {
        SecretError::NotFound => {
            tracing::error!(%account_id, reason = "not_found", "{UNREADABLE_PASSWORD}");
            Refusal::SecretFailed
        }
        SecretError::Authentication => {
            tracing::error!(%account_id, reason = "authentication", "{UNREADABLE_PASSWORD}");
            Refusal::SecretFailed
        }
        SecretError::Database(StoreError::Unavailable(_)) => {
            tracing::error!(%account_id, reason = "database_unavailable", "{UNREADABLE_PASSWORD}");
            Refusal::Unavailable
        }
        other => {
            tracing::error!(%account_id, reason = %other, "{UNREADABLE_PASSWORD}");
            Refusal::SecretFailed
        }
    }
}

async fn read_password(
    secrets: &dyn SecretStore,
    context: &AuthContext,
    reference: &SecretRef,
    account_id: Uuid,
) -> Result<Secret, Refusal> {
    let read = secrets.get(context.scope(), PURPOSE_SIP_ACCOUNT, reference);
    let mut plaintext = match tokio::time::timeout(STORE_TIMEOUT, read).await {
        Ok(Ok(plaintext)) => plaintext,
        Ok(Err(error)) => return Err(secret_failure(account_id, &error)),
        Err(_) => {
            tracing::error!(%account_id, reason = "timeout", "{UNREADABLE_PASSWORD}");
            return Err(Refusal::Unavailable);
        }
    };
    match String::from_utf8(std::mem::take(&mut *plaintext)) {
        Ok(password) => Ok(Secret::new(password)),
        Err(error) => {
            drop(Zeroizing::new(error.into_bytes()));
            tracing::error!(%account_id, reason = "not_utf8", "{UNREADABLE_PASSWORD}");
            Err(Refusal::SecretFailed)
        }
    }
}

fn encode(response: CredentialsResponse, account_id: Uuid) -> Result<Zeroizing<Vec<u8>>, Refusal> {
    if let Err(error) = response.validate() {
        tracing::error!(%account_id, %error, "a credentials response failed validation");
        return Err(Refusal::Internal);
    }
    let escaped =
        response.account_id.len() + response.auth_user.len() + response.password.expose().len();
    let mut body = Zeroizing::new(Vec::with_capacity(
        escaped
            .saturating_mul(MAX_ESCAPE_BYTES)
            .saturating_add(ENVELOPE_BYTES),
    ));
    match serde_json::to_writer(&mut *body, &response) {
        Ok(()) => Ok(body),
        Err(error) => {
            tracing::error!(%account_id, category = ?error.classify(), "cannot encode a credentials response");
            Err(Refusal::Internal)
        }
    }
}

fn audit_event(
    context: &AuthContext,
    action: &str,
    account: Option<Uuid>,
    details: Value,
) -> NewAuditEvent {
    NewAuditEvent {
        actor: format!("user:{}", context.user_id()),
        action: action.to_owned(),
        target: account.map(|id| format!("sip_account:{id}")),
        details,
    }
}

async fn record_delivery(
    state: &CredentialsState,
    context: &AuthContext,
    device_id: Uuid,
    account_id: Uuid,
) -> Result<(), Refusal> {
    let event = audit_event(
        context,
        DELIVERED_ACTION,
        Some(account_id),
        json!({
            "session_id": context.session_id().to_string(),
            "device_id": device_id.to_string(),
            "client_id": context.client_id().as_str(),
            "mode": "static",
        }),
    );
    let append = audit::append(state.tokens.pool(), context.scope(), &event);
    match tokio::time::timeout(STORE_TIMEOUT, append).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => {
            tracing::error!(%account_id, %error, "cannot audit a credential delivery, so it is withheld");
            Err(Refusal::AuditFailed)
        }
        Err(_) => {
            tracing::error!(%account_id, "auditing a credential delivery timed out, so it is withheld");
            Err(Refusal::AuditFailed)
        }
    }
}

async fn record_denial(
    state: &CredentialsState,
    context: &AuthContext,
    account: Option<Uuid>,
    cause: &'static str,
) {
    if !state
        .api
        .limiter
        .audit_denial(context.session_id(), Instant::now())
    {
        state
            .api
            .metrics
            .unaudited_denials
            .fetch_add(1, Ordering::Relaxed);
        tracing::debug!(
            cause,
            "a refused credential request exceeded the audit rate"
        );
        return;
    }
    let event = audit_event(
        context,
        DENIED_ACTION,
        account,
        json!({
            "reason": cause,
            "session_id": context.session_id().to_string(),
            "device_id": context.device_id().map(|id| id.to_string()),
            "client_id": context.client_id().as_str(),
        }),
    );
    let append = audit::append(state.tokens.pool(), context.scope(), &event);
    match tokio::time::timeout(STORE_TIMEOUT, append).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::error!(%error, cause, "cannot audit a refused credential request");
        }
        Err(_) => tracing::error!(cause, "auditing a refused credential request timed out"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(per_minute: u32, per_user_per_minute: u32, audited: u32) -> CredentialsConfig {
        CredentialsConfig {
            per_minute,
            per_user_per_minute,
            audited_denials_per_minute: audited,
        }
    }

    #[test]
    fn sessions_and_users_have_separate_windows_and_a_refusal_spends_neither() {
        let limiter = Limiter::new(&config(2, 3, 1), 100);
        let start = Instant::now();
        let (ada, first, second) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        assert_eq!(limiter.admit(first, ada, start), Admission::Allow);
        assert_eq!(limiter.admit(first, ada, start), Admission::Allow);
        let later = start + Duration::from_millis(20_500);
        assert_eq!(
            limiter.admit(first, ada, later),
            Admission::Limit {
                retry_after_secs: 40
            }
        );
        assert_eq!(limiter.admit(second, ada, later), Admission::Allow);
        assert!(matches!(
            limiter.admit(second, ada, later),
            Admission::Limit { .. }
        ));
        assert_eq!(
            limiter.admit(Uuid::now_v7(), Uuid::now_v7(), later),
            Admission::Allow
        );
        let next = start + WINDOW;
        assert_eq!(limiter.admit(first, ada, next), Admission::Allow);
        assert_eq!(limiter.admit(first, ada, next), Admission::Allow);
        assert_eq!(limiter.admit(second, ada, next), Admission::Allow);
        assert!(matches!(
            limiter.admit(second, ada, next),
            Admission::Limit { .. }
        ));
    }

    #[test]
    fn denial_audits_are_rationed_per_session() {
        let limiter = Limiter::new(&config(1, 1, 2), 100);
        let now = Instant::now();
        let session = Uuid::now_v7();
        assert!(limiter.audit_denial(session, now));
        assert!(limiter.audit_denial(session, now));
        assert!(!limiter.audit_denial(session, now));
        assert!(limiter.audit_denial(Uuid::now_v7(), now));
        assert!(limiter.audit_denial(session, now + WINDOW));
    }

    #[test]
    fn tracked_windows_stay_within_capacity() {
        let limiter = Limiter::new(&config(1, 100, 1), 3);
        let start = Instant::now();
        let user = Uuid::now_v7();
        for offset in 0..10 {
            let at = start + Duration::from_millis(offset);
            assert_eq!(limiter.admit(Uuid::now_v7(), user, at), Admission::Allow);
        }
        let counts = limiter.counts.lock().unwrap();
        assert_eq!(counts.sessions.entries.len(), 3);
        assert_eq!(counts.users.entries.len(), 1);
    }

    #[test]
    fn metrics_list_every_reason_with_fixed_labels() {
        let metrics = CredentialsMetrics::new();
        metrics.delivered.fetch_add(2, Ordering::Relaxed);
        metrics.refused(Reason::AccountNotFound);
        let text = String::from_utf8(metrics.render()).unwrap();
        assert!(
            text.contains("\nhail_credentials_delivered_total 2\n"),
            "{text}"
        );
        assert!(
            text.contains("hail_credentials_refused_total{reason=\"account_not_found\"} 1\n"),
            "{text}"
        );
        assert!(text.contains("hail_credentials_unaudited_denials_total 0\n"));
        assert_eq!(
            text.matches("hail_credentials_refused_total{").count(),
            REASONS.len()
        );
        for (index, reason) in REASONS.iter().enumerate() {
            assert_eq!(*reason as usize, index);
        }
    }

    #[test]
    fn the_auth_user_falls_back_to_the_user_part_of_the_aor() {
        assert_eq!(
            auth_user(Some("1001x"), "sip:1001@pbx.example").as_deref(),
            Some("1001x")
        );
        assert_eq!(
            auth_user(Some(""), "SIPS:a@b@pbx.example").as_deref(),
            Some("a@b")
        );
        assert_eq!(
            auth_user(None, "sip:1001@pbx.example").as_deref(),
            Some("1001")
        );
        for aor in ["sip:pbx.example", "sip:@pbx.example", "tel:1001@x", "1001"] {
            assert_eq!(auth_user(None, aor), None, "{aor}");
        }
    }

    #[test]
    fn encoding_validates_and_never_outgrows_the_wiped_buffer() {
        let account_id = Uuid::now_v7();
        let response = |mode| CredentialsResponse {
            account_id: account_id.to_string(),
            mode,
            auth_user: "1001\u{1}".to_owned(),
            password: Secret::new("\u{1}\u{2}\"\\x"),
            realm: None,
            expires_at: None,
        };
        let body = encode(response(CredentialMode::Static), account_id).unwrap();
        assert_eq!(
            body.capacity(),
            (36 + 5 + 5) * MAX_ESCAPE_BYTES + ENVELOPE_BYTES
        );
        let parsed: CredentialsResponse = serde_json::from_slice(&body).unwrap();
        assert!(parsed == response(CredentialMode::Static));
        assert!(matches!(
            encode(response(CredentialMode::Ephemeral), account_id),
            Err(Refusal::Internal)
        ));
    }

    #[test]
    fn account_ids_are_hyphenated_uuids_only() {
        let id = Uuid::now_v7();
        assert_eq!(account_id(Ok(Path(id.to_string()))), Some(id));
        for bad in [
            id.simple().to_string(),
            id.braced().to_string(),
            id.urn().to_string(),
            "x".repeat(36),
            String::new(),
        ] {
            assert_eq!(account_id(Ok(Path(bad.clone()))), None, "{bad}");
        }
    }
}
