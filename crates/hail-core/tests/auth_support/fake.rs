use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::{CODE, Form, code_reply, credentials_step, lock, method, parse_form, s256};

pub struct Script {
    pub methods: Vec<Value>,
    pub challenge: Vec<(u16, Value)>,
    pub issuer: Option<String>,
    pub discovery_status: u16,
    pub discovery_location: Option<String>,
    pub discovery_padding: usize,
    pub token_redirect: bool,
    pub refresh_failure: Option<(u16, &'static str)>,
    pub refresh_delay: Duration,
    pub token_type: &'static str,
    pub expires_in: u64,
}

impl Default for Script {
    fn default() -> Script {
        Script {
            methods: vec![method("local", "challenge")],
            challenge: vec![(200, credentials_step()), (200, code_reply())],
            issuer: None,
            discovery_status: 200,
            discovery_location: None,
            discovery_padding: 0,
            token_redirect: false,
            refresh_failure: None,
            refresh_delay: Duration::from_millis(50),
            token_type: "Bearer",
            expires_in: 600,
        }
    }
}

#[derive(Default)]
pub struct Fake {
    pub script: Mutex<Script>,
    pub issuer: String,
    pub challenges: Mutex<Vec<Form>>,
    pub tokens: Mutex<Vec<Form>>,
    pub revokes: Mutex<Vec<Form>>,
    pub client_headers: Mutex<Vec<Option<String>>>,
    pub discovery_hits: AtomicUsize,
    pub refreshes: AtomicUsize,
    pub elsewhere_hits: AtomicUsize,
    pub pkce: Mutex<Option<String>>,
    pub redirect: Mutex<Option<String>>,
    pub generation: AtomicUsize,
    pub refresh_token: Mutex<Option<String>>,
}

fn reply(status: u16, body: Value) -> Response {
    let status = StatusCode::from_u16(status).unwrap();
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(body),
    )
        .into_response()
}

fn oauth_error(status: u16, error: &str) -> Response {
    reply(status, json!({ "error": error }))
}

async fn discovery(State(fake): State<Arc<Fake>>) -> Response {
    fake.discovery_hits.fetch_add(1, Ordering::SeqCst);
    let script = lock(&fake.script);
    if let Some(location) = &script.discovery_location {
        let status = StatusCode::from_u16(script.discovery_status).unwrap();
        return (status, [(header::LOCATION, location.clone())]).into_response();
    }
    let issuer = script.issuer.clone().unwrap_or_else(|| fake.issuer.clone());
    let document = json!({
        "issuer": issuer,
        "name": "Fake",
        "api": [1],
        "min_client_version": "1.0.0",
        "dev_mode": true,
        "auth_methods": script.methods,
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        },
        "padding": "x".repeat(script.discovery_padding)
    });
    reply(script.discovery_status, document)
}

async fn challenge(State(fake): State<Arc<Fake>>, headers: HeaderMap, body: String) -> Response {
    let form = parse_form(&body);
    lock(&fake.client_headers).push(
        headers
            .get("hail-client")
            .map(|value| value.to_str().unwrap().to_owned()),
    );
    let index = {
        let mut challenges = lock(&fake.challenges);
        challenges.push(form.clone());
        challenges.len() - 1
    };
    if index == 0 {
        *lock(&fake.pkce) = form.get("code_challenge").cloned();
    }
    let Some((status, mut body)) = lock(&fake.script).challenge.get(index).cloned() else {
        return oauth_error(400, "invalid_session");
    };
    if body["status"] == "step" {
        body["auth_session"] = json!(format!("session-{index}"));
    }
    reply(status, body)
}

impl Fake {
    fn issue(&self) -> Value {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let refresh = format!("refresh-{generation}");
        *lock(&self.refresh_token) = Some(refresh.clone());
        let (token_type, expires_in) = {
            let script = lock(&self.script);
            (script.token_type, script.expires_in)
        };
        json!({
            "access_token": format!("access-{generation}"),
            "token_type": token_type,
            "expires_in": expires_in,
            "refresh_token": refresh,
            "device_id": "device-1"
        })
    }

    fn code_grant(&self, form: &Form) -> Response {
        let challenge = lock(&self.pkce).clone();
        let verified = form.get("code").map(String::as_str) == Some(CODE)
            && form
                .get("code_verifier")
                .is_some_and(|verifier| Some(s256(verifier)) == challenge)
            && form.get("redirect_uri") == lock(&self.redirect).as_ref();
        if verified {
            reply(200, self.issue())
        } else {
            oauth_error(400, "invalid_grant")
        }
    }

    async fn refresh_grant(&self, form: &Form) -> Response {
        self.refreshes.fetch_add(1, Ordering::SeqCst);
        let (failure, delay) = {
            let script = lock(&self.script);
            (script.refresh_failure, script.refresh_delay)
        };
        tokio::time::sleep(delay).await;
        if let Some((status, error)) = failure {
            return oauth_error(status, error);
        }
        let current = lock(&self.refresh_token).clone();
        if form.get("refresh_token") != current.as_ref() {
            *lock(&self.refresh_token) = None;
            return oauth_error(400, "invalid_grant");
        }
        reply(200, self.issue())
    }
}

async fn token(State(fake): State<Arc<Fake>>, headers: HeaderMap, body: String) -> Response {
    let form = parse_form(&body);
    lock(&fake.client_headers).push(
        headers
            .get("hail-client")
            .map(|value| value.to_str().unwrap().to_owned()),
    );
    lock(&fake.tokens).push(form.clone());
    if lock(&fake.script).token_redirect {
        return (
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, "/elsewhere")],
        )
            .into_response();
    }
    match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => fake.code_grant(&form),
        Some("refresh_token") => fake.refresh_grant(&form).await,
        _ => oauth_error(400, "unsupported_grant_type"),
    }
}

async fn revoke(State(fake): State<Arc<Fake>>, body: String) -> Response {
    lock(&fake.revokes).push(parse_form(&body));
    StatusCode::OK.into_response()
}

async fn elsewhere(State(fake): State<Arc<Fake>>) -> Response {
    fake.elsewhere_hits.fetch_add(1, Ordering::SeqCst);
    reply(200, json!({}))
}

pub struct FakeServer {
    pub fake: Arc<Fake>,
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeServer {
    pub async fn start(script: Script) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = Arc::new(Fake {
            script: Mutex::new(script),
            issuer: format!("http://127.0.0.1:{}", addr.port()),
            ..Fake::default()
        });
        let router = Router::new()
            .route("/.well-known/hail", get(discovery))
            .route("/oauth/challenge", post(challenge))
            .route("/oauth/token", post(token))
            .route("/oauth/revoke", post(revoke))
            .route("/elsewhere", get(elsewhere).post(elsewhere))
            .with_state(Arc::clone(&fake));
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        FakeServer { fake, addr, task }
    }

    pub fn url(&self) -> String {
        self.fake.issuer.clone()
    }

    pub fn script(&self) -> MutexGuard<'_, Script> {
        lock(&self.fake.script)
    }
}
