#![allow(dead_code)]

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::{RawQuery, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, BrowserOpenError, BrowserOpener, CallbackPages, ManualClock,
    MemorySecretStore, RedirectMode, SecretKey, SecretKind, SecretStore, Session, SrvFuture,
    SrvLookup, Transport,
};
use hail_core::avatar::{AvatarLimits, Avatars, DIR_NAME};
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::sync::Notify;

pub const ID: &str = "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e";
pub const TOKEN: &str = "h0123456789abcdef";
pub const NEXT: &str = "h1111111111111111";
pub const IMMUTABLE: &str = "private, max-age=31536000, immutable";

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn user(n: u8) -> String {
    format!("0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d{n:02x}")
}

pub fn jpeg(user_id: &str, token: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
    bytes.extend_from_slice(user_id.as_bytes());
    bytes.extend_from_slice(token.as_bytes());
    bytes
}

pub fn file_name(origin: &str, user_id: &str) -> String {
    Sha256::digest(format!("{origin}|{user_id}"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn listed(cache: &Path) -> Vec<String> {
    entries(&cache.join(DIR_NAME))
}

pub fn entries(dir: &Path) -> Vec<String> {
    let Ok(listed) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = listed
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub path: String,
    pub query: Option<String>,
    pub authorization: Option<String>,
    pub if_none_match: Option<String>,
}

pub enum Script {
    Image(&'static str),
    Answer {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
    },
    Hold,
    HoldImage(&'static str),
}

impl Script {
    pub fn status(status: u16, headers: &[(&'static str, &str)]) -> Script {
        Script::Answer {
            status,
            headers: headers
                .iter()
                .map(|(name, value)| (*name, (*value).to_owned()))
                .collect(),
            body: Vec::new(),
        }
    }
}

pub struct Fake {
    pub issuer: String,
    pub seen: Mutex<Vec<Seen>>,
    pub script: Mutex<VecDeque<Script>>,
    pub release: Notify,
    pub issued: AtomicUsize,
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn version(query: Option<&str>) -> String {
    query
        .and_then(|query| query.strip_prefix("v="))
        .unwrap_or_default()
        .to_owned()
}

fn image(user_id: &str, token: &str, cache: &str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg".to_owned()),
            (header::ETAG, format!("\"{token}\"")),
            (header::CACHE_CONTROL, cache.to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        jpeg(user_id, token),
    )
        .into_response()
}

async fn picture(
    State(fake): State<Arc<Fake>>,
    RawQuery(query): RawQuery,
    request: Request,
) -> Response {
    let path = request.uri().path().to_owned();
    let headers = request.headers();
    lock(&fake.seen).push(Seen {
        path: path.clone(),
        query: query.clone(),
        authorization: header_text(headers, header::AUTHORIZATION),
        if_none_match: header_text(headers, header::IF_NONE_MATCH),
    });
    let user_id = path
        .trim_start_matches("/api/v1/users/")
        .trim_end_matches("/avatar")
        .to_owned();
    let token = version(query.as_deref());
    let scripted = lock(&fake.script).pop_front();
    match scripted {
        None => image(&user_id, &token, IMMUTABLE),
        Some(Script::Image(cache)) => image(&user_id, &token, cache),
        Some(Script::Hold) => {
            fake.release.notified().await;
            image(&user_id, &token, IMMUTABLE)
        }
        Some(Script::HoldImage(cache)) => {
            fake.release.notified().await;
            image(&user_id, &token, cache)
        }
        Some(Script::Answer {
            status,
            headers,
            body,
        }) => {
            let mut response = (StatusCode::from_u16(status).unwrap(), body).into_response();
            for (name, value) in headers {
                response.headers_mut().insert(name, value.parse().unwrap());
            }
            response
        }
    }
}

async fn discovery(State(fake): State<Arc<Fake>>) -> Response {
    axum::Json(json!({
        "issuer": fake.issuer,
        "name": "Fake",
        "api": [1],
        "min_client_version": "1.0.0",
        "dev_mode": true,
        "auth_methods": [{ "id": "local", "type": "password", "label": "Local", "flow": "challenge" }],
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    }))
    .into_response()
}

async fn token(State(fake): State<Arc<Fake>>) -> Response {
    let issued = fake.issued.fetch_add(1, Ordering::SeqCst) + 1;
    axum::Json(json!({
        "access_token": format!("access-{issued}"),
        "token_type": "Bearer",
        "expires_in": 86_400,
        "refresh_token": "refresh-1",
        "device_id": "device-1"
    }))
    .into_response()
}

async fn anything(State(fake): State<Arc<Fake>>, headers: HeaderMap, request: Request) -> Response {
    lock(&fake.seen).push(Seen {
        path: request.uri().path().to_owned(),
        query: request.uri().query().map(str::to_owned),
        authorization: header_text(&headers, header::AUTHORIZATION),
        if_none_match: header_text(&headers, header::IF_NONE_MATCH),
    });
    StatusCode::NOT_FOUND.into_response()
}

pub struct FakeServer {
    pub fake: Arc<Fake>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeServer {
    pub async fn start() -> FakeServer {
        FakeServer::serve(true).await
    }

    pub async fn elsewhere() -> FakeServer {
        FakeServer::serve(false).await
    }

    async fn serve(issuer: bool) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Arc::new(Fake {
            issuer: format!("http://127.0.0.1:{port}"),
            seen: Mutex::new(Vec::new()),
            script: Mutex::new(VecDeque::new()),
            release: Notify::new(),
            issued: AtomicUsize::new(0),
        });
        let router = if issuer {
            Router::new()
                .route("/.well-known/hail", get(discovery))
                .route("/oauth/token", post(token))
                .route("/oauth/revoke", post(|| async { StatusCode::OK }))
                .route("/api/v1/users/{id}/avatar", get(picture))
        } else {
            Router::new()
        };
        let router = router.fallback(anything).with_state(Arc::clone(&fake));
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        FakeServer { fake, task }
    }

    pub fn requests(&self) -> Vec<Seen> {
        lock(&self.fake.seen).clone()
    }

    pub fn count(&self) -> usize {
        lock(&self.fake.seen).len()
    }

    pub async fn arrived(&self, count: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while self.count() < count {
            assert!(std::time::Instant::now() < deadline, "no request arrived");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub fn script(&self, step: Script) {
        lock(&self.fake.script).push_back(step);
    }

    pub fn origin(&self) -> &str {
        &self.fake.issuer
    }
}

struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _url: &url::Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError("no browser in tests".to_owned()))
    }
}

struct NoSrv;

impl SrvLookup for NoSrv {
    fn lookup<'a>(&'a self, _name: &'a str) -> SrvFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub async fn session(server: &FakeServer, clock: Arc<ManualClock>) -> Session {
    let store = Arc::new(MemorySecretStore::new());
    let deps = AuthDeps {
        secrets: store.clone(),
        clock,
        browser: Arc::new(NoBrowser),
        srv: Arc::new(NoSrv),
    };
    let config = AuthConfig {
        client_id: ClientId::Desktop,
        client_info: ClientInfo {
            app: "hail-desktop".to_owned(),
            version: "1.0.0".to_owned(),
            core: "1.0.0".to_owned(),
            platform: Platform::Macos,
            caps: Vec::new(),
        },
        transport: Transport::TlsOrLoopbackHttp,
        callback_pages: CallbackPages {
            success: "signed in".to_owned(),
            failure: "failed".to_owned(),
        },
        browser_timeout: Duration::from_secs(10),
        redirect: RedirectMode::Loopback,
    };
    let client = AuthClient::new(config, deps).unwrap();
    let discovered = client.discover(&server.fake.issuer).await.unwrap();
    let refresh = SecretKey::new(SecretKind::RefreshToken, discovered.issuer());
    store.save(&refresh, &Secret::new("refresh-0")).unwrap();
    client.restore(&discovered).await.unwrap().unwrap()
}

pub fn avatars(clock: &Arc<ManualClock>, cache: &Path, limits: AvatarLimits) -> Avatars {
    Avatars::new(Handle::current(), clock.clone(), Some(cache), limits)
}

pub struct Lab {
    pub server: FakeServer,
    pub clock: Arc<ManualClock>,
    pub session: Session,
    pub avatars: Avatars,
}

impl Lab {
    pub async fn start(cache: &Path) -> Lab {
        Lab::with_limits(cache, AvatarLimits::default()).await
    }

    pub async fn with_limits(cache: &Path, limits: AvatarLimits) -> Lab {
        let server = FakeServer::start().await;
        let clock = Arc::new(ManualClock::new());
        let session = session(&server, clock.clone()).await;
        let avatars = avatars(&clock, cache, limits);
        avatars.bind(session.clone());
        Lab {
            server,
            clock,
            session,
            avatars,
        }
    }

    pub async fn get(&self, user_id: &str, token: &str) -> Option<Vec<u8>> {
        tokio::time::timeout(Duration::from_secs(20), self.avatars.get(user_id, token))
            .await
            .expect("the picture did not arrive")
            .map(|bytes| bytes.to_vec())
    }
}
