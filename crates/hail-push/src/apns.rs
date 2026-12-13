use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use reqwest::redirect::Policy;
use serde_json::json;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{PushError, Reason};
use crate::handle::{ApnsHandle, Environment};
use crate::token::{ProviderKey, ProviderToken, SigningFailed};
use crate::{Delivered, Push, PushFuture, PushSender};

pub const PRODUCTION_URL: &str = "https://api.push.apple.com";
pub const SANDBOX_URL: &str = "https://api.sandbox.push.apple.com";
const VOIP_SUFFIX: &str = ".voip";
const MAX_TOPIC_CHARS: usize = 200;
const MAX_ANSWER_BYTES: usize = 4096;
const MAX_DETAIL_CHARS: usize = 300;
const PAYLOAD_VERSION: u8 = 1;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error(
        "the APNs topic must be the app's bundle ID (letters, digits, `.` and `-`, without the `.voip` suffix)"
    )]
    Topic,
    #[error(
        "the APNs base URL must be an http or https URL with a host and without credentials, query or fragment"
    )]
    BaseUrl,
    #[error("no trusted root certificates were found for the connection to APNs")]
    Roots,
    #[error("cannot set up TLS for APNs: {0}")]
    Tls(String),
    #[error("cannot set up the HTTP/2 client for APNs: {0}")]
    Client(String),
}

pub fn is_topic(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_TOPIC_CHARS
        && !text.starts_with('.')
        && !text.ends_with('.')
        && !text.contains("..")
        && !text.ends_with(VOIP_SUFFIX)
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    production: Url,
    sandbox: Url,
}

impl Endpoints {
    pub fn apple() -> Endpoints {
        Endpoints {
            production: Url::parse(PRODUCTION_URL).expect("the APNs production URL is valid"),
            sandbox: Url::parse(SANDBOX_URL).expect("the APNs sandbox URL is valid"),
        }
    }

    pub fn single(base: &str) -> Result<Endpoints, SetupError> {
        let url = Url::parse(base.trim()).map_err(|_| SetupError::BaseUrl)?;
        let acceptable = matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none();
        if !acceptable {
            return Err(SetupError::BaseUrl);
        }
        Ok(Endpoints {
            production: url.clone(),
            sandbox: url,
        })
    }

    pub fn url(&self, environment: Environment) -> &Url {
        match environment {
            Environment::Production => &self.production,
            Environment::Sandbox => &self.sandbox,
        }
    }

    fn need_tls(&self) -> bool {
        self.production.scheme() == "https" || self.sandbox.scheme() == "https"
    }
}

#[derive(Debug, Clone)]
pub struct ApnsConfig {
    pub topic: String,
    pub endpoints: Endpoints,
    pub retry_delay: Duration,
}

impl ApnsConfig {
    pub fn new(topic: &str) -> ApnsConfig {
        ApnsConfig {
            topic: topic.to_owned(),
            endpoints: Endpoints::apple(),
            retry_delay: DEFAULT_RETRY_DELAY,
        }
    }
}

pub struct ApnsSender {
    client: reqwest::Client,
    token: ProviderToken,
    topic: String,
    endpoints: Endpoints,
    retry_delay: Duration,
}

impl fmt::Debug for ApnsSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApnsSender")
            .field("topic", &self.topic)
            .field("endpoints", &self.endpoints)
            .field("retry_delay", &self.retry_delay)
            .finish_non_exhaustive()
    }
}

struct Prepared {
    push_type: &'static str,
    topic: String,
    priority: &'static str,
    expiration: String,
    body: Vec<u8>,
}

struct Answer {
    status: u16,
    reason: Option<Reason>,
    apns_id: Option<Uuid>,
    issued_at: u64,
}

enum Verdict {
    Delivered,
    InvalidHandle,
    Retry,
    ProviderToken,
    Refused,
}

fn verdict(status: u16, reason: Option<&Reason>) -> Verdict {
    let reason = reason.map(Reason::as_str);
    match (status, reason) {
        (200, _) => Verdict::Delivered,
        (410, _) => Verdict::InvalidHandle,
        (400, Some("BadDeviceToken" | "DeviceTokenNotForTopic")) => Verdict::InvalidHandle,
        (429, Some("TooManyProviderTokenUpdates")) => Verdict::Refused,
        (429, _) | (500..=599, _) => Verdict::Retry,
        (403, Some("ExpiredProviderToken" | "InvalidProviderToken" | "MissingProviderToken")) => {
            Verdict::ProviderToken
        }
        _ => Verdict::Refused,
    }
}

fn since_epoch(now: SystemTime) -> Duration {
    now.duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn tls_config(endpoints: &Endpoints) -> Result<rustls::ClientConfig, SetupError> {
    let mut roots = rustls::RootCertStore::empty();
    if endpoints.need_tls() {
        let native = rustls_native_certs::load_native_certs();
        if !native.errors.is_empty() {
            tracing::warn!(
                errors = native.errors.len(),
                "some system root certificates could not be loaded"
            );
        }
        let (_, ignored) = roots.add_parsable_certificates(native.certs);
        if ignored > 0 {
            tracing::debug!(ignored, "ignored unparsable system root certificates");
        }
        if roots.is_empty() {
            return Err(SetupError::Roots);
        }
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| SetupError::Tls(error.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec()];
    Ok(config)
}

fn transport_detail(error: reqwest::Error, token: &str) -> String {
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
    let mut detail = detail.replace(token, "<token>");
    if detail.chars().count() > MAX_DETAIL_CHARS {
        detail = detail.chars().take(MAX_DETAIL_CHARS).collect();
    }
    detail
}

impl ApnsSender {
    pub fn new(key: ProviderKey, config: ApnsConfig) -> Result<ApnsSender, SetupError> {
        if !is_topic(&config.topic) {
            return Err(SetupError::Topic);
        }
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(tls_config(&config.endpoints)?)
            .http2_prior_knowledge()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(Policy::none())
            .build()
            .map_err(|error| SetupError::Client(error.without_url().to_string()))?;
        Ok(ApnsSender {
            client,
            token: ProviderToken::new(key),
            topic: config.topic,
            endpoints: config.endpoints,
            retry_delay: config.retry_delay,
        })
    }

    fn prepare(&self, push: &Push, now: SystemTime) -> Prepared {
        let since = since_epoch(now);
        let sent_at = u64::try_from(since.as_millis()).unwrap_or(u64::MAX);
        match push {
            Push::Call(call) => Prepared {
                push_type: "voip",
                topic: format!("{}{VOIP_SUFFIX}", self.topic),
                priority: "10",
                expiration: (since + call.ttl).as_secs().to_string(),
                body: json!({
                    "hail": {
                        "v": PAYLOAD_VERSION,
                        "k": "call",
                        "w": call.wake_id.to_string(),
                        "a": call.account_id.to_string(),
                        "t": sent_at,
                    }
                })
                .to_string()
                .into_bytes(),
            },
            Push::Update { ttl } => Prepared {
                push_type: "background",
                topic: self.topic.clone(),
                priority: "5",
                expiration: (since + *ttl).as_secs().to_string(),
                body: json!({
                    "aps": {"content-available": 1},
                    "hail": {"v": PAYLOAD_VERSION, "k": "update", "t": sent_at},
                })
                .to_string()
                .into_bytes(),
            },
        }
    }

    async fn attempt(&self, handle: &ApnsHandle, prepared: &Prepared) -> Result<Answer, PushError> {
        let bearer = self
            .token
            .bearer_at(since_epoch(SystemTime::now()).as_secs())?;
        let value = Zeroizing::new(format!("bearer {}", bearer.value.as_str()));
        let mut authorization = HeaderValue::from_str(&value).map_err(|_| SigningFailed)?;
        authorization.set_sensitive(true);
        let base = self.endpoints.url(handle.environment()).as_str();
        let url = format!("{}/3/device/{}", base.trim_end_matches('/'), handle.token());
        let response = self
            .client
            .post(url)
            .header(AUTHORIZATION, authorization)
            .header("apns-push-type", prepared.push_type)
            .header("apns-topic", prepared.topic.as_str())
            .header("apns-priority", prepared.priority)
            .header("apns-expiration", prepared.expiration.as_str())
            .header(CONTENT_TYPE, "application/json")
            .body(prepared.body.clone())
            .send()
            .await
            .map_err(|error| PushError::Transport(transport_detail(error, handle.token())))?;
        let status = response.status().as_u16();
        let apns_id = response
            .headers()
            .get("apns-id")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| Uuid::parse_str(value).ok());
        let reason = if status == 200 {
            None
        } else {
            read_reason(response).await
        };
        Ok(Answer {
            status,
            reason,
            apns_id,
            issued_at: bearer.issued_at,
        })
    }

    async fn deliver(&self, handle: &ApnsHandle, push: &Push) -> Result<Delivered, PushError> {
        let prepared = self.prepare(push, SystemTime::now());
        let mut retried = false;
        loop {
            let answer = self.attempt(handle, &prepared).await?;
            let Answer {
                status,
                reason,
                apns_id,
                issued_at,
            } = answer;
            match verdict(status, reason.as_ref()) {
                Verdict::Delivered => return Ok(Delivered { apns_id }),
                Verdict::InvalidHandle => return Err(PushError::InvalidHandle { status, reason }),
                Verdict::Retry if !retried => {
                    retried = true;
                    tokio::time::sleep(self.retry_delay).await;
                }
                Verdict::Retry => return Err(PushError::Unavailable { status, reason }),
                Verdict::ProviderToken => {
                    self.token.forget(issued_at);
                    return Err(PushError::Refused { status, reason });
                }
                Verdict::Refused => return Err(PushError::Refused { status, reason }),
            }
        }
    }
}

async fn read_reason(mut response: reqwest::Response) -> Option<Reason> {
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > MAX_ANSWER_BYTES {
                    return None;
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => return Reason::from_body(&body),
            Err(_) => return None,
        }
    }
}

impl PushSender for ApnsSender {
    fn send<'a>(&'a self, handle: &'a ApnsHandle, push: &'a Push) -> PushFuture<'a> {
        Box::pin(self.deliver(handle, push))
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use serde_json::Value;

    use super::*;
    use crate::CallWake;
    use crate::fake::{FakeAnswer, FakeApns};
    use crate::token::tests::{KEY_ID, TEAM_ID, decode, test_pem};

    const TOKEN: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const TOPIC: &str = "dev.globalart.hail";

    fn handle(environment: &str) -> ApnsHandle {
        format!("apns:{environment}:{TOKEN}").parse().unwrap()
    }

    fn sender(base: &str) -> (ApnsSender, Vec<u8>) {
        let (pem, public_key) = test_pem();
        let key = ProviderKey::from_pem(pem.as_bytes(), KEY_ID, TEAM_ID).unwrap();
        let config = ApnsConfig {
            topic: TOPIC.to_owned(),
            endpoints: Endpoints::single(base).unwrap(),
            retry_delay: Duration::from_millis(10),
        };
        (ApnsSender::new(key, config).unwrap(), public_key)
    }

    async fn fake() -> FakeApns {
        FakeApns::start(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap()
    }

    fn call() -> Push {
        Push::Call(CallWake {
            account_id: Uuid::from_u128(7),
            wake_id: Uuid::from_u128(9),
            ttl: Duration::from_secs(25),
        })
    }

    fn assert_clean(text: &str, bearer: Option<&str>) {
        assert!(!text.contains(TOKEN), "{text}");
        if let Some(bearer) = bearer {
            assert!(!text.contains(bearer), "{text}");
        }
    }

    #[test]
    fn the_environment_picks_the_apple_host() {
        let apple = Endpoints::apple();
        assert_eq!(
            apple.url(Environment::Sandbox).as_str(),
            "https://api.sandbox.push.apple.com/"
        );
        assert_eq!(
            apple.url(Environment::Production).as_str(),
            "https://api.push.apple.com/"
        );
        for refused in [
            "ftp://fake",
            "http://user:pw@fake",
            "http://fake/?q",
            "not a url",
            "http://",
        ] {
            assert!(Endpoints::single(refused).is_err(), "{refused}");
        }
        for (topic, accepted) in [
            (TOPIC, true),
            ("dev.globalart.hail.voip", false),
            ("", false),
            (".dev", false),
            ("dev..hail", false),
            ("dev/hail", false),
        ] {
            assert_eq!(is_topic(topic), accepted, "{topic}");
        }
    }

    #[test]
    fn apns_answers_map_to_outcomes() {
        let reason = |text: &str| Reason::new(text);
        let cases = [
            (200, None, "delivered"),
            (410, reason("Unregistered"), "invalid"),
            (410, reason("ExpiredToken"), "invalid"),
            (400, reason("BadDeviceToken"), "invalid"),
            (400, reason("DeviceTokenNotForTopic"), "invalid"),
            (400, reason("BadTopic"), "refused"),
            (400, None, "refused"),
            (429, reason("TooManyRequests"), "retry"),
            (429, reason("TooManyProviderTokenUpdates"), "refused"),
            (500, reason("InternalServerError"), "retry"),
            (503, reason("ServiceUnavailable"), "retry"),
            (403, reason("ExpiredProviderToken"), "provider"),
            (403, reason("BadCertificate"), "refused"),
            (413, reason("PayloadTooLarge"), "refused"),
        ];
        for (status, reason, expected) in cases {
            let got = match verdict(status, reason.as_ref()) {
                Verdict::Delivered => "delivered",
                Verdict::InvalidHandle => "invalid",
                Verdict::Retry => "retry",
                Verdict::ProviderToken => "provider",
                Verdict::Refused => "refused",
            };
            assert_eq!(got, expected, "{status} {reason:?}");
        }
    }

    #[tokio::test]
    async fn a_voip_push_carries_the_apns_headers_and_only_opaque_ids() {
        let fake = fake().await;
        let (sender, public_key) = sender(&fake.base_url());
        let before = since_epoch(SystemTime::now());
        let delivered = sender.send(&handle("sandbox"), &call()).await.unwrap();
        let after = since_epoch(SystemTime::now());
        assert!(delivered.apns_id.is_some());
        let received = fake.received();
        assert_eq!(received.len(), 1);
        let push = &received[0];
        assert_eq!(push.version, hyper::Version::HTTP_2);
        assert_eq!(push.method, "POST");
        assert_eq!(push.path, format!("/3/device/{TOKEN}"));
        assert_eq!(push.header("apns-push-type"), Some("voip"));
        assert_eq!(push.header("apns-topic"), Some("dev.globalart.hail.voip"));
        assert_eq!(push.header("apns-priority"), Some("10"));
        let expiration: u64 = push.header("apns-expiration").unwrap().parse().unwrap();
        assert!(expiration >= before.as_secs() + 25 && expiration <= after.as_secs() + 25);
        assert_eq!(push.header("apns-collapse-id"), None);
        let bearer = push.header("authorization").unwrap();
        let jwt = bearer.strip_prefix("bearer ").unwrap();
        let (header, claims) = decode(jwt, &public_key);
        assert_eq!(header["kid"], KEY_ID);
        assert_eq!(claims["iss"], TEAM_ID);
        let body: Value = serde_json::from_slice(&push.body).unwrap();
        let sent_at = body["hail"]["t"].as_u64().unwrap();
        assert!(sent_at >= before.as_millis() as u64 && sent_at <= after.as_millis() as u64);
        assert_eq!(
            body,
            json!({"hail": {
                "v": 1,
                "k": "call",
                "w": Uuid::from_u128(9).to_string(),
                "a": Uuid::from_u128(7).to_string(),
                "t": sent_at,
            }})
        );

        sender
            .send(
                &handle("production"),
                &Push::Update {
                    ttl: Duration::from_secs(60),
                },
            )
            .await
            .unwrap();
        let update = &fake.received()[1];
        assert_eq!(update.header("apns-push-type"), Some("background"));
        assert_eq!(update.header("apns-topic"), Some(TOPIC));
        assert_eq!(update.header("apns-priority"), Some("5"));
        assert_eq!(update.header("authorization"), Some(bearer));
        let body: Value = serde_json::from_slice(&update.body).unwrap();
        assert_eq!(body["aps"], json!({"content-available": 1}));
        assert_eq!(body["hail"]["k"], "update");
    }

    #[tokio::test]
    async fn an_unregistered_token_invalidates_the_handle_without_leaking_it() {
        let fake = fake().await;
        let (sender, _) = sender(&fake.base_url());
        fake.queue(FakeAnswer::error(410, "Unregistered"));
        let error = sender.send(&handle("sandbox"), &call()).await.unwrap_err();
        assert!(error.invalidates_handle());
        assert_eq!(error.code(), "invalid_token");
        assert_eq!(error.status(), Some(410));
        assert_eq!(error.reason().map(Reason::as_str), Some("Unregistered"));
        let bearer = fake.received()[0]
            .header("authorization")
            .unwrap()
            .to_owned();
        assert_clean(&error.to_string(), Some(&bearer));
        assert_clean(&format!("{error:?}"), Some(&bearer));
        assert_eq!(fake.received().len(), 1);

        fake.queue(FakeAnswer::error(400, "BadTopic"));
        let error = sender.send(&handle("sandbox"), &call()).await.unwrap_err();
        assert!(!error.invalidates_handle());
        assert_eq!(error.code(), "refused");
        assert_clean(&format!("{error} {error:?}"), Some(&bearer));
    }

    #[tokio::test]
    async fn throttling_and_server_errors_are_retried_once() {
        let fake = fake().await;
        let (sender, _) = sender(&fake.base_url());
        fake.queue(FakeAnswer::error(429, "TooManyRequests"));
        sender.send(&handle("sandbox"), &call()).await.unwrap();
        assert_eq!(fake.received().len(), 2);

        fake.queue(FakeAnswer::error(503, "ServiceUnavailable"));
        fake.queue(FakeAnswer::error(500, "InternalServerError"));
        let error = sender.send(&handle("sandbox"), &call()).await.unwrap_err();
        assert_eq!(error.code(), "unavailable");
        assert_eq!(error.status(), Some(500));
        assert_eq!(fake.received().len(), 4);
        let bearer = fake.received()[0]
            .header("authorization")
            .unwrap()
            .to_owned();
        assert_clean(&format!("{error} {error:?}"), Some(&bearer));
    }

    #[tokio::test]
    async fn provider_token_refusals_are_not_retried_and_the_token_is_kept_while_young() {
        let fake = fake().await;
        let (sender, _) = sender(&fake.base_url());
        fake.queue(FakeAnswer::error(403, "ExpiredProviderToken"));
        let error = sender.send(&handle("sandbox"), &call()).await.unwrap_err();
        assert_eq!(error.code(), "refused");
        fake.queue(FakeAnswer::error(429, "TooManyProviderTokenUpdates"));
        let error = sender.send(&handle("sandbox"), &call()).await.unwrap_err();
        assert_eq!(error.code(), "refused");
        assert_eq!(error.status(), Some(429));
        sender.send(&handle("sandbox"), &call()).await.unwrap();
        let received = fake.received();
        assert_eq!(received.len(), 3);
        assert_eq!(
            received[0].header("authorization"),
            received[2].header("authorization")
        );
    }

    #[tokio::test]
    async fn transport_errors_name_no_token() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let (sender, _) = sender(&format!("http://{address}"));
        let error = sender.send(&handle("sandbox"), &call()).await.unwrap_err();
        assert_eq!(error.code(), "transport");
        assert_clean(&format!("{error} {error:?}"), None);
    }
}
