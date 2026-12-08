use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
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

struct Fake {
    advertised: String,
    redirect: Option<String>,
    hits: AtomicUsize,
    profiles: AtomicUsize,
    connections: Arc<AtomicUsize>,
    down: AtomicBool,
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
        });
        let app = Router::new()
            .route("/.well-known/hail", get(document))
            .route("/oauth/token", post(token))
            .route("/api/v1/me/profile", get(counted_profile))
            .route("/api/v1/me/accounts/{id}/credentials", post(credentials))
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

async fn token() -> axum::Json<Value> {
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
    axum::Json(profile_with("allow"))
}

pub async fn profile() -> axum::Json<Value> {
    axum::Json(profile_with("allow"))
}

pub fn profile_with(manual_accounts: &str) -> Value {
    json!({
        "schema_version": 1,
        "organisation": { "name": "Fake Org" },
        "user": { "display_name": "Alice Example", "email": "alice@example.org" },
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
