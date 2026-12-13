#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, BrowserOpenError, BrowserOpener, CallbackPages, ManualClock,
    MemorySecretStore, RedirectMode, SecretKey, SecretKind, SecretStore, Session, SrvFuture,
    SrvLookup, Transport,
};
use hail_core::directory::Directory;
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Notify;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub query: Vec<(String, String)>,
    pub authorization: Option<String>,
    pub hail_client: bool,
}

#[derive(Debug, Clone)]
pub enum Script {
    Status {
        status: u16,
        code: &'static str,
        retry_after: Option<u64>,
    },
    Body(Value),
    Hold,
}

pub struct Fake {
    pub issuer: String,
    pub people: Vec<Value>,
    pub seen: Mutex<Vec<Seen>>,
    pub script: Mutex<VecDeque<Script>>,
    pub reject_first: AtomicUsize,
    pub tokens: AtomicUsize,
    pub release: Notify,
}

fn problem(status: u16, code: &str, retry_after: Option<u64>) -> Response {
    let mut response = (
        StatusCode::from_u16(status).unwrap(),
        [(header::CONTENT_TYPE, "application/problem+json")],
        json!({ "type": "about:blank", "status": status, "code": code }).to_string(),
    )
        .into_response();
    if let Some(seconds) = retry_after {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, seconds.to_string().parse().unwrap());
    }
    response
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
    let generation = fake.tokens.fetch_add(1, Ordering::SeqCst) + 1;
    axum::Json(json!({
        "access_token": format!("access-{generation}"),
        "token_type": "Bearer",
        "expires_in": 600,
        "refresh_token": format!("refresh-{generation}"),
        "device_id": "device-1"
    }))
    .into_response()
}

async fn directory(
    State(fake): State<Arc<Fake>>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    lock(&fake.seen).push(Seen {
        query: query.clone(),
        authorization: headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        hail_client: headers.get("hail-client").is_some(),
    });
    let rejected = fake.reject_first.load(Ordering::SeqCst) > 0;
    if rejected {
        fake.reject_first.fetch_sub(1, Ordering::SeqCst);
        return problem(401, "invalid_token", None);
    }
    let scripted = lock(&fake.script).pop_front();
    match scripted {
        Some(Script::Status {
            status,
            code,
            retry_after,
        }) => return problem(status, code, retry_after),
        Some(Script::Body(body)) => return axum::Json(body).into_response(),
        Some(Script::Hold) => fake.release.notified().await,
        None => {}
    }
    let get = |name: &str| {
        query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let text = get("q").unwrap_or_default().to_lowercase();
    let limit: usize = get("limit")
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let offset: usize = get("cursor")
        .and_then(|value| value.strip_prefix("c").and_then(|n| n.parse().ok()))
        .unwrap_or(0);
    let matching: Vec<&Value> = fake
        .people
        .iter()
        .filter(|person| {
            let name = person["name"].as_str().unwrap_or_default().to_lowercase();
            let extension = person["extensions"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|ext| ext.as_str().is_some_and(|ext| ext.starts_with(&text)));
            text.is_empty() || name.contains(&text) || extension
        })
        .collect();
    let page: Vec<&&Value> = matching.iter().skip(offset).take(limit).collect();
    let next = (offset + limit < matching.len()).then(|| format!("c{}", offset + limit));
    axum::Json(json!({ "entries": page, "next_cursor": next })).into_response()
}

pub struct FakeDirectory {
    pub fake: Arc<Fake>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeDirectory {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeDirectory {
    pub async fn start(people: Vec<Value>) -> FakeDirectory {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Arc::new(Fake {
            issuer: format!("http://127.0.0.1:{port}"),
            people,
            seen: Mutex::new(Vec::new()),
            script: Mutex::new(VecDeque::new()),
            reject_first: AtomicUsize::new(0),
            tokens: AtomicUsize::new(0),
            release: Notify::new(),
        });
        let router = Router::new()
            .route("/.well-known/hail", get(discovery))
            .route("/oauth/token", post(token))
            .route("/oauth/revoke", post(|| async { StatusCode::OK }))
            .route("/api/v1/directory", get(directory))
            .with_state(Arc::clone(&fake));
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        FakeDirectory { fake, task }
    }

    pub fn requests(&self) -> Vec<Seen> {
        lock(&self.fake.seen).clone()
    }

    pub fn script(&self, step: Script) {
        lock(&self.fake.script).push_back(step);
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

pub async fn eventually(mut check: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

pub struct Lab {
    pub server: FakeDirectory,
    pub clock: Arc<ManualClock>,
    pub session: Session,
    pub directory: Directory,
}

pub fn person(id: &str, name: &str, extensions: &[&str]) -> Value {
    json!({
        "id": id,
        "name": name,
        "email": format!("{id}@example.org"),
        "department": "Support",
        "extensions": extensions
    })
}

impl Lab {
    pub async fn start(people: Vec<Value>) -> Lab {
        let server = FakeDirectory::start(people).await;
        let store = Arc::new(MemorySecretStore::new());
        let clock = Arc::new(ManualClock::new());
        let deps = AuthDeps {
            secrets: store.clone(),
            clock: clock.clone(),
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
        let session = client.restore(&discovered).await.unwrap().unwrap();
        let directory = Directory::new(session.clone()).unwrap();
        Lab {
            server,
            clock,
            session,
            directory,
        }
    }
}
