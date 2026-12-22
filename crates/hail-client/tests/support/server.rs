use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::serve::ListenerExt;
use hail_core::Core;
use hail_core::CoreConfig;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use hail_client::SESSION_ISSUER_SETTING;
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_proto::Secret;
use hail_proto::discovery::Issuer;

pub const REFRESH_TOKEN: &str = "refresh-token-7781";
pub const LINE_ID: &str = "line-1";
pub const LINE_AOR: &str = "sip:line-1@pbx.example";
pub const LINE_AUTH_USER: &str = "auth-line-1";
pub const LINE_PASSWORD: &str = "line-pass-5150";
pub const EDGE_ID: &str = "edge-1";
pub const EDGE_AUTH_USER: &str = "line-7f3a";
pub const USER_ID: &str = "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e";
pub const AVATAR: &str = "h0123456789abcdef";

struct Fake {
    advertised: String,
    redirect: Option<String>,
    hits: AtomicUsize,
    profiles: AtomicUsize,
    connections: Arc<AtomicUsize>,
    down: AtomicBool,
    edge: AtomicBool,
    edge_static: AtomicBool,
    push: AtomicBool,
    tokens: AtomicUsize,
    device_puts: Mutex<Vec<Value>>,
    device_answers: Mutex<VecDeque<(u16, Option<u64>)>>,
}

pub struct Discovery {
    pub issuer: String,
    fake: Arc<Fake>,
    task: tokio::task::JoinHandle<()>,
}

impl Discovery {
    pub async fn start(issuer_override: Option<&str>) -> Discovery {
        Discovery::serve(issuer_override, None).await
    }

    pub async fn redirecting_to(target: &str) -> Discovery {
        Discovery::serve(None, Some(target)).await
    }

    async fn serve(issuer_override: Option<&str>, redirect: Option<&str>) -> Discovery {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let fake = Arc::new(Fake {
            advertised: issuer_override.unwrap_or(&issuer).to_owned(),
            redirect: redirect.map(|target| format!("{target}/.well-known/hail")),
            hits: AtomicUsize::new(0),
            profiles: AtomicUsize::new(0),
            connections: Arc::new(AtomicUsize::new(0)),
            down: AtomicBool::new(false),
            edge: AtomicBool::new(false),
            edge_static: AtomicBool::new(false),
            push: AtomicBool::new(false),
            tokens: AtomicUsize::new(0),
            device_puts: Mutex::new(Vec::new()),
            device_answers: Mutex::new(VecDeque::new()),
        });
        let app = Router::new()
            .route("/.well-known/hail", get(document))
            .route("/oauth/token", post(token))
            .route("/api/v1/me/profile", get(counted_profile))
            .route(
                "/api/v1/me/accounts/{id}/credentials",
                post(counted_credentials),
            )
            .route("/api/v1/me/device", put(device))
            .with_state(Arc::clone(&fake));
        let connections = Arc::clone(&fake.connections);
        let listener = listener.tap_io(move |_| {
            connections.fetch_add(1, Ordering::SeqCst);
        });
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Discovery { issuer, fake, task }
    }

    pub fn hits(&self) -> usize {
        self.fake.hits.load(Ordering::SeqCst)
    }

    pub fn connections(&self) -> usize {
        self.fake.connections.load(Ordering::SeqCst)
    }

    pub fn profiles(&self) -> usize {
        self.fake.profiles.load(Ordering::SeqCst)
    }

    pub fn set_down(&self, down: bool) {
        self.fake.down.store(down, Ordering::SeqCst);
    }

    pub fn set_edge_line(&self, offered: bool) {
        self.fake.edge.store(offered, Ordering::SeqCst);
    }

    pub fn set_edge_line_static(&self, fixed: bool) {
        self.fake.edge_static.store(fixed, Ordering::SeqCst);
    }

    pub fn tokens(&self) -> usize {
        self.fake.tokens.load(Ordering::SeqCst)
    }

    pub fn set_push(&self, enabled: bool) {
        self.fake.push.store(enabled, Ordering::SeqCst);
    }

    pub fn answer_device_puts(&self, statuses: &[u16]) {
        let answers = statuses.iter().map(|status| (*status, None));
        self.fake.device_answers.lock().unwrap().extend(answers);
    }

    pub fn answer_device_put_later(&self, status: u16, retry_after: u64) {
        self.fake
            .device_answers
            .lock()
            .unwrap()
            .push_back((status, Some(retry_after)));
    }

    pub fn device_puts(&self) -> Vec<Value> {
        self.fake.device_puts.lock().unwrap().clone()
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn document(State(fake): State<Arc<Fake>>) -> Response {
    fake.hits.fetch_add(1, Ordering::SeqCst);
    if fake.down.load(Ordering::SeqCst) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Some(target) = &fake.redirect {
        return (StatusCode::FOUND, [(header::LOCATION, target.clone())]).into_response();
    }
    axum::Json(json!({
        "issuer": fake.advertised,
        "name": "Fake Org",
        "api": [1],
        "min_client_version": "1.0.0",
        "dev_mode": true,
        "auth_methods": [{ "id": "local", "type": "password", "label": "Password", "flow": "challenge" }],
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    }))
    .into_response()
}

async fn token(State(fake): State<Arc<Fake>>) -> axum::Json<Value> {
    fake.tokens.fetch_add(1, Ordering::SeqCst);
    axum::Json(json!({
        "access_token": "access-1",
        "token_type": "Bearer",
        "expires_in": 600,
        "refresh_token": REFRESH_TOKEN,
        "device_id": "device-1"
    }))
}

async fn counted_profile(State(fake): State<Arc<Fake>>) -> axum::Json<Value> {
    fake.profiles.fetch_add(1, Ordering::SeqCst);
    let mut profile = profile_with("allow");
    if fake.push.load(Ordering::SeqCst) {
        profile["push"] = json!({ "enabled": true });
    }
    if fake.edge.load(Ordering::SeqCst)
        && let Some(accounts) = profile["accounts"].as_array_mut()
    {
        let sip_server = json!({ "id": "pbx", "domain": "pbx.example", "label": "PBX" });
        accounts.push(if fake.edge_static.load(Ordering::SeqCst) {
            json!({
                "id": EDGE_ID,
                "aor": "sip:alice@pbx.example",
                "credential_mode": "static",
                "sip_server": sip_server
            })
        } else {
            json!({
                "id": EDGE_ID,
                "aor": "sip:alice@pbx.example",
                "credential_mode": "edge",
                "requires": ["edge"],
                "edge": { "uri": "sips:edge.example:5061" },
                "sip_server": sip_server
            })
        });
    }
    axum::Json(profile)
}

async fn device(State(fake): State<Arc<Fake>>, axum::Json(body): axum::Json<Value>) -> Response {
    fake.device_puts.lock().unwrap().push(body);
    let (status, retry_after) = fake
        .device_answers
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or((200, None));
    let status = StatusCode::from_u16(status).unwrap();
    if status.is_success() {
        return (status, axum::Json(json!({ "push_registered": true }))).into_response();
    }
    match retry_after {
        Some(after) => (status, [(header::RETRY_AFTER, after.to_string())]).into_response(),
        None => status.into_response(),
    }
}

async fn counted_credentials(
    State(fake): State<Arc<Fake>>,
    Path(id): Path<String>,
) -> axum::Json<Value> {
    if id == EDGE_ID && fake.edge_static.load(Ordering::SeqCst) {
        return axum::Json(json!({
            "account_id": id,
            "mode": "static",
            "auth_user": EDGE_AUTH_USER,
            "password": "edge-pass-8812"
        }));
    }
    credentials(Path(id)).await
}

pub async fn profile() -> axum::Json<Value> {
    axum::Json(profile_with("allow"))
}

pub fn profile_with(manual_accounts: &str) -> Value {
    json!({
        "schema_version": 1,
        "organisation": { "name": "Fake Org" },
        "user": {
            "display_name": "Alice Example",
            "email": "alice@example.org",
            "id": USER_ID,
            "avatar": AVATAR
        },
        "policy": { "offline_grace_days": 7, "manual_accounts": manual_accounts },
        "accounts": [{
            "id": LINE_ID,
            "aor": LINE_AOR,
            "credential_mode": "static",
            "sip_server": { "id": "pbx", "domain": "pbx.example", "label": "PBX" }
        }]
    })
}

pub async fn credentials(Path(id): Path<String>) -> axum::Json<Value> {
    if id == EDGE_ID {
        return axum::Json(json!({
            "account_id": id,
            "mode": "edge",
            "auth_user": EDGE_AUTH_USER,
            "password": "edge-pass-8812",
            "realm": "edge.example"
        }));
    }
    axum::Json(json!({
        "account_id": id,
        "mode": "static",
        "auth_user": LINE_AUTH_USER,
        "password": LINE_PASSWORD
    }))
}

pub async fn remember_issuer(dir: &std::path::Path, issuer: &str) {
    let config = CoreConfig::new(dir);
    let core = tokio::task::spawn_blocking(move || Core::start(config))
        .await
        .unwrap()
        .unwrap();
    core.settings()
        .set(SESSION_ISSUER_SETTING, issuer)
        .await
        .unwrap();
    core.shutdown().await.unwrap();
}

pub async fn stored_issuer(dir: &std::path::Path) -> Option<String> {
    let config = CoreConfig::new(dir);
    let core = tokio::task::spawn_blocking(move || Core::start(config))
        .await
        .unwrap()
        .unwrap();
    let issuer = core
        .settings()
        .get_text(SESSION_ISSUER_SETTING)
        .await
        .unwrap();
    core.shutdown().await.unwrap();
    issuer
}

pub fn store_with_token(issuer: &str) -> Arc<MemorySecretStore> {
    let store = Arc::new(MemorySecretStore::new());
    let issuer: Issuer = issuer.parse().unwrap();
    store
        .save(
            &SecretKey::new(SecretKind::RefreshToken, &issuer),
            &Secret::new(REFRESH_TOKEN),
        )
        .unwrap();
    store
}
