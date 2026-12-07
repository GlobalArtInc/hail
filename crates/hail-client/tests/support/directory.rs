use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use super::server::{REFRESH_TOKEN, credentials, profile};

pub const SLOW: &str = "slow-query";
pub const BUSY: &str = "busy-query";
pub const DOWN: &str = "down-query";
pub const NEXT: &str = "page-2";

pub struct Fake {
    issuer: String,
    pub queries: Mutex<Vec<Vec<(String, String)>>>,
    pub hits: AtomicUsize,
    pub slow_arrived: Notify,
}

pub struct DirectoryServer {
    pub fake: Arc<Fake>,
    task: tokio::task::JoinHandle<()>,
}

impl DirectoryServer {
    pub async fn start() -> DirectoryServer {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let fake = Arc::new(Fake {
            issuer: format!("http://{}", listener.local_addr().unwrap()),
            queries: Mutex::new(Vec::new()),
            hits: AtomicUsize::new(0),
            slow_arrived: Notify::new(),
        });
        let app = Router::new()
            .route("/.well-known/hail", get(document))
            .route("/oauth/token", post(token))
            .route("/api/v1/me/profile", get(profile))
            .route("/api/v1/me/accounts/{id}/credentials", post(credentials))
            .route("/api/v1/directory", get(directory))
            .with_state(Arc::clone(&fake));
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        DirectoryServer { fake, task }
    }

    pub fn issuer(&self) -> &str {
        &self.fake.issuer
    }

    pub fn hits(&self) -> usize {
        self.fake.hits.load(Ordering::SeqCst)
    }
}

impl Drop for DirectoryServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn document(State(fake): State<Arc<Fake>>) -> axum::Json<Value> {
    axum::Json(json!({
        "issuer": fake.issuer,
        "name": "Fake Org",
        "api": [1],
        "min_client_version": "1.0.0",
        "auth_methods": [{ "id": "local", "type": "password", "label": "Password", "flow": "challenge" }],
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    }))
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

fn person(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "extensions": ["201"], "email": null, "department": "Sales" })
}

async fn directory(State(fake): State<Arc<Fake>>, uri: Uri) -> Response {
    let query: Vec<(String, String)> =
        url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    fake.hits.fetch_add(1, Ordering::SeqCst);
    fake.queries.lock().unwrap().push(query.clone());
    let q = query
        .iter()
        .find(|(key, _)| key == "q")
        .map(|(_, value)| value.as_str());
    let cursor = query
        .iter()
        .any(|(key, value)| key == "cursor" && value == NEXT);
    match q {
        Some(SLOW) => {
            fake.slow_arrived.notify_one();
            std::future::pending::<()>().await;
            StatusCode::NO_CONTENT.into_response()
        }
        Some(BUSY) => (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "7")]).into_response(),
        Some(DOWN) => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "30")],
        )
            .into_response(),
        _ if cursor => {
            axum::Json(json!({ "entries": [person("u3", "Cleo Hart")] })).into_response()
        }
        _ => axum::Json(json!({
            "entries": [person("u1", "Ann Lee"), person("u2", "Bob Stone")],
            "next_cursor": NEXT
        }))
        .into_response(),
    }
}
