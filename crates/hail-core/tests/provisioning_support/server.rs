use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::{Notify, broadcast, watch};

use super::lock;

#[derive(Debug, Clone)]
pub struct Scripted {
    pub account: String,
    pub status: u16,
    pub code: &'static str,
    pub retry_after: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum Push {
    Event(Value),
    Close(u16),
    Drop,
}

pub struct Fake {
    pub issuer: String,
    pub profile: Mutex<Value>,
    pub passwords: Mutex<BTreeMap<String, String>>,
    pub modes: Mutex<BTreeMap<String, &'static str>>,
    pub revoked: AtomicBool,
    pub failing: AtomicBool,
    pub down: watch::Sender<bool>,
    pub events_status: AtomicU16,
    pub retry_after: AtomicU64,
    pub profile_requests: AtomicUsize,
    pub handshakes: AtomicUsize,
    pub rejecting: AtomicBool,
    pub rejecting_on: Mutex<BTreeSet<&'static str>>,
    pub rejected: Mutex<Vec<&'static str>>,
    pub scripted: Mutex<Vec<Scripted>>,
    pub log: Arc<Mutex<Vec<String>>>,
    pub if_none_match: Mutex<Vec<Option<String>>>,
    pub stream_queries: Mutex<Vec<Option<String>>>,
    pub stream_tokens: Mutex<Vec<String>>,
    pub pushes: broadcast::Sender<Push>,
    pub generation: AtomicUsize,
    pub revoke_hold: AtomicBool,
    pub revoke_requests: AtomicUsize,
    pub revoke_release: Notify,
}

fn problem_after(status: StatusCode, code: &str, retry_after: Option<u64>) -> Response {
    let mut response = problem(status, code);
    if let Some(seconds) = retry_after {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, seconds.to_string().parse().unwrap());
    }
    response
}

fn problem(status: StatusCode, code: &str) -> Response {
    let mut response = (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        json!({ "type": "about:blank", "status": status.as_u16(), "code": code }).to_string(),
    )
        .into_response();
    if status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            "Bearer error=\"invalid_token\"".parse().unwrap(),
        );
    }
    response
}

impl Fake {
    fn is_down(&self) -> bool {
        *self.down.borrow() || self.failing.load(Ordering::SeqCst)
    }

    fn asked_delay(&self) -> Option<u64> {
        match self.retry_after.load(Ordering::SeqCst) {
            0 => None,
            seconds => Some(seconds),
        }
    }

    fn admit(&self, headers: &HeaderMap, endpoint: &'static str) -> Result<String, Response> {
        if self.is_down() {
            return Err(problem_after(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                self.asked_delay(),
            ));
        }
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|token| token.starts_with("access-"))
            .map(str::to_owned);
        let client = headers.get("hail-client").is_some();
        let rejecting = self.revoked.load(Ordering::SeqCst)
            || self.rejecting.load(Ordering::SeqCst)
            || lock(&self.rejecting_on).contains(endpoint);
        match token {
            Some(token) if client && !rejecting => Ok(token),
            _ => {
                lock(&self.rejected).push(endpoint);
                Err(problem(StatusCode::UNAUTHORIZED, "invalid_token"))
            }
        }
    }

    pub fn etag(&self) -> String {
        let body = lock(&self.profile).to_string();
        format!(
            "\"{}\"",
            URL_SAFE_NO_PAD.encode(Sha256::digest(body.as_bytes()))
        )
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
    if fake.is_down() {
        return problem(StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    }
    if fake.revoked.load(Ordering::SeqCst) {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "invalid_grant" })),
        )
            .into_response();
    }
    let generation = fake.generation.fetch_add(1, Ordering::SeqCst) + 1;
    axum::Json(json!({
        "access_token": format!("access-{generation}"),
        "token_type": "Bearer",
        "expires_in": 600,
        "refresh_token": format!("refresh-{generation}"),
        "device_id": "device-1"
    }))
    .into_response()
}

async fn revoke(State(fake): State<Arc<Fake>>) -> StatusCode {
    fake.revoke_requests.fetch_add(1, Ordering::SeqCst);
    if fake.revoke_hold.load(Ordering::SeqCst) {
        fake.revoke_release.notified().await;
    }
    StatusCode::OK
}

async fn serve_profile(State(fake): State<Arc<Fake>>, headers: HeaderMap) -> Response {
    fake.profile_requests.fetch_add(1, Ordering::SeqCst);
    if let Err(refusal) = fake.admit(&headers, "profile") {
        return refusal;
    }
    let asked = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    lock(&fake.if_none_match).push(asked.clone());
    let tag = fake.etag();
    if asked.as_deref() == Some(tag.as_str()) {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response();
    }
    let body = lock(&fake.profile).to_string();
    (
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (header::ETAG, tag),
        ],
        body,
    )
        .into_response()
}

async fn credentials(
    State(fake): State<Arc<Fake>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(refusal) = fake.admit(&headers, "credentials") {
        return refusal;
    }
    lock(&fake.log).push(format!("credentials {id}"));
    let scripted = {
        let mut scripted = lock(&fake.scripted);
        let found = scripted.iter().position(|reply| reply.account == id);
        found.map(|index| scripted.remove(index))
    };
    if let Some(reply) = scripted {
        let status = StatusCode::from_u16(reply.status).unwrap();
        return problem_after(status, reply.code, reply.retry_after);
    }
    let Some(password) = lock(&fake.passwords).get(&id).cloned() else {
        return problem(StatusCode::NOT_FOUND, "account_not_found");
    };
    let mode = lock(&fake.modes).get(&id).copied().unwrap_or("static");
    axum::Json(json!({
        "account_id": id,
        "mode": mode,
        "auth_user": format!("auth-{id}"),
        "password": password
    }))
    .into_response()
}

async fn events(
    State(fake): State<Arc<Fake>>,
    headers: HeaderMap,
    Query(query): Query<BTreeMap<String, String>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    fake.handshakes.fetch_add(1, Ordering::SeqCst);
    let forced = if fake.is_down() {
        503
    } else {
        fake.events_status.load(Ordering::SeqCst)
    };
    if forced != 0 {
        lock(&fake.stream_queries).push(query.get("last_event_id").cloned());
        return problem_after(
            StatusCode::from_u16(forced).unwrap(),
            "unavailable",
            fake.asked_delay(),
        );
    }
    let token = match fake.admit(&headers, "events") {
        Ok(token) => token,
        Err(refusal) => return refusal,
    };
    lock(&fake.stream_queries).push(query.get("last_event_id").cloned());
    lock(&fake.stream_tokens).push(token);
    let pushes = fake.pushes.subscribe();
    let down = fake.down.subscribe();
    upgrade.on_upgrade(move |socket| stream(socket, pushes, down))
}

async fn stopped(down: &mut watch::Receiver<bool>) {
    if down.wait_for(|down| *down).await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn stream(
    mut socket: WebSocket,
    mut pushes: broadcast::Receiver<Push>,
    mut down: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            push = pushes.recv() => match push {
                Ok(Push::Event(event)) => {
                    if socket.send(Message::Text(event.to_string().into())).await.is_err() {
                        return;
                    }
                }
                Ok(Push::Close(code)) => {
                    let frame = CloseFrame { code, reason: "".into() };
                    let _ = socket.send(Message::Close(Some(frame))).await;
                    return;
                }
                Ok(Push::Drop) | Err(_) => return,
            },
            () = stopped(&mut down) => return,
            received = socket.recv() => if received.is_none() {
                return;
            },
        }
    }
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
    pub async fn start(profile: Value, passwords: &[(&str, &str)]) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (pushes, _) = broadcast::channel(16);
        let fake = Arc::new(Fake {
            issuer: format!("http://127.0.0.1:{port}"),
            profile: Mutex::new(profile),
            passwords: Mutex::new(
                passwords
                    .iter()
                    .map(|(id, password)| ((*id).to_owned(), (*password).to_owned()))
                    .collect(),
            ),
            modes: Mutex::new(BTreeMap::new()),
            revoked: AtomicBool::new(false),
            failing: AtomicBool::new(false),
            down: watch::Sender::new(false),
            events_status: AtomicU16::new(0),
            retry_after: AtomicU64::new(0),
            profile_requests: AtomicUsize::new(0),
            handshakes: AtomicUsize::new(0),
            rejecting: AtomicBool::new(false),
            rejecting_on: Mutex::new(BTreeSet::new()),
            rejected: Mutex::new(Vec::new()),
            scripted: Mutex::new(Vec::new()),
            log: Arc::new(Mutex::new(Vec::new())),
            if_none_match: Mutex::new(Vec::new()),
            stream_queries: Mutex::new(Vec::new()),
            stream_tokens: Mutex::new(Vec::new()),
            pushes,
            generation: AtomicUsize::new(0),
            revoke_hold: AtomicBool::new(false),
            revoke_requests: AtomicUsize::new(0),
            revoke_release: Notify::new(),
        });
        let router = Router::new()
            .route("/.well-known/hail", get(discovery))
            .route("/oauth/token", post(token))
            .route("/oauth/revoke", post(revoke))
            .route("/api/v1/me/profile", get(serve_profile))
            .route("/api/v1/me/accounts/{id}/credentials", post(credentials))
            .route("/api/v1/events", get(events))
            .with_state(Arc::clone(&fake));
        let mut halted = fake.down.subscribe();
        let task = tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move { stopped(&mut halted).await })
                .await
                .unwrap();
        });
        FakeServer { fake, task }
    }

    pub fn url(&self) -> String {
        self.fake.issuer.clone()
    }

    pub fn push(&self, push: Push) {
        self.fake.pushes.send(push).unwrap();
    }

    pub fn stop(&self) {
        self.fake.down.send_replace(true);
    }
}
