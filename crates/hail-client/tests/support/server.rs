use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use hail_core::Core;
use hail_core::CoreConfig;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use hail_client::SESSION_ISSUER_SETTING;
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_proto::Secret;
use hail_proto::discovery::Issuer;

pub const REFRESH_TOKEN: &str = "refresh-token-7781";

pub struct Discovery {
    pub issuer: String,
    pub hits: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Discovery {
    pub async fn start(issuer_override: Option<&str>) -> Discovery {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let advertised = issuer_override.unwrap_or(&issuer).to_owned();
        let hits = Arc::new(AtomicUsize::new(0));
        let state = (advertised, Arc::clone(&hits));
        let app = Router::new()
            .route("/.well-known/hail", get(document))
            .with_state(state);
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Discovery { issuer, hits, task }
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn document(State((issuer, hits)): State<(String, Arc<AtomicUsize>)>) -> axum::Json<Value> {
    hits.fetch_add(1, Ordering::SeqCst);
    axum::Json(json!({
        "issuer": issuer,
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
