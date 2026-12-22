use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hail_client::wire::{
    AccountKind, AccountStatusWire, Mirror, SessionKind, SignInStep, WireState,
};
use hail_client::{Client, Request, Subscription};
use hail_core::auth::{BrowserOpenError, BrowserOpener};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::watch;
use url::{Url, form_urlencoded};

use super::server::{AVATAR, REFRESH_TOKEN, USER_ID, credentials, profile_with};
use super::{request, until};

pub const PASSWORD: &str = "challenge-pass-3141";
pub const OTP: &str = "otp-value-776655";
pub const CODE: &str = "code-5a7e";
pub const ACCESS_TOKEN: &str = "access-token-2718";
pub const AUTH_SESSION: &str = "auth-session-1618";
pub const AVATAR_BYTES: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];

pub type Form = BTreeMap<String, String>;

pub struct Fake {
    pub issuer: String,
    replies: Mutex<VecDeque<(u16, Value, Option<u64>)>>,
    pub answers: Mutex<Vec<Form>>,
    held: watch::Sender<bool>,
    profile_held: watch::Sender<bool>,
    pub discovered: AtomicUsize,
    pub revoked: AtomicBool,
    pub revokes: AtomicUsize,
    pub exchanged: AtomicUsize,
    pub manual_accounts: Mutex<&'static str>,
    only: Mutex<Option<Vec<String>>>,
    pub pictures: AtomicUsize,
    pub avatar: Mutex<String>,
}

pub struct SigninServer {
    pub fake: Arc<Fake>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for SigninServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct ClosedPort {
    _socket: TcpSocket,
    issuer: String,
}

impl ClosedPort {
    pub fn bind() -> ClosedPort {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let issuer = format!("http://{}", socket.local_addr().unwrap());
        ClosedPort {
            _socket: socket,
            issuer,
        }
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }
}

pub fn credentials_step(error: Option<&str>) -> (u16, Value, Option<u64>) {
    let mut body = json!({
        "status": "step",
        "step": "credentials",
        "fields": [
            { "name": "username", "kind": "text", "label": "Email" },
            { "name": "password", "kind": "secret", "label": "Password" }
        ]
    });
    if let Some(code) = error {
        body["error"] = json!({ "code": code, "message": "Wrong user name or password" });
    }
    (200, body, None)
}

pub fn otp_step() -> (u16, Value, Option<u64>) {
    let body = json!({
        "status": "step",
        "step": "otp",
        "message": "Enter the code from your app",
        "fields": [
            { "name": "code", "kind": "otp", "label": "One-time code" },
            { "name": "team", "kind": "choice", "label": "Team", "required": false,
              "options": [{ "value": "sales", "label": "Sales" }] }
        ]
    });
    (200, body, None)
}

pub fn unknown_step() -> (u16, Value, Option<u64>) {
    let body = json!({
        "status": "step",
        "step": "key",
        "fields": [{ "name": "key", "kind": "webauthn", "label": "Security key" }]
    });
    (200, body, None)
}

pub fn code_reply() -> (u16, Value, Option<u64>) {
    (
        200,
        json!({ "status": "code", "authorization_code": CODE }),
        None,
    )
}

pub fn rate_limited(seconds: u64) -> (u16, Value, Option<u64>) {
    (
        429,
        json!({ "error": "temporarily_unavailable" }),
        Some(seconds),
    )
}

fn parse_form(text: &str) -> Form {
    form_urlencoded::parse(text.as_bytes())
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

fn oauth_error(error: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(json!({ "error": error })),
    )
        .into_response()
}

async fn document(State(fake): State<Arc<Fake>>) -> Response {
    let mut held = fake.held.subscribe();
    let _ = held.wait_for(|held| !held).await;
    fake.discovered.fetch_add(1, Ordering::SeqCst);
    let methods = [
        json!({ "id": "local", "type": "password", "label": "Password", "flow": "challenge" }),
        json!({ "id": "sso", "type": "oidc", "label": "Company SSO", "flow": "browser" }),
        json!({ "id": "kerberos", "type": "kerberos", "label": "Windows", "flow": "negotiate" }),
    ];
    let only = fake.only.lock().unwrap().clone();
    let methods: Vec<Value> = methods
        .into_iter()
        .filter(|method| {
            only.as_ref()
                .is_none_or(|ids| ids.iter().any(|id| method["id"] == id.as_str()))
        })
        .collect();
    axum::Json(json!({
        "issuer": fake.issuer,
        "name": "Fake Org",
        "api": [1],
        "min_client_version": "1.0.0",
        "auth_methods": methods,
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    }))
    .into_response()
}

async fn challenge(State(fake): State<Arc<Fake>>, body: String) -> Response {
    fake.answers.lock().unwrap().push(parse_form(&body));
    let Some((status, mut body, retry_after)) = fake.replies.lock().unwrap().pop_front() else {
        return oauth_error("invalid_session");
    };
    if body["status"] == "step" {
        body["auth_session"] = json!(AUTH_SESSION);
    }
    let mut response = (StatusCode::from_u16(status).unwrap(), axum::Json(body)).into_response();
    if let Some(seconds) = retry_after {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, seconds.to_string().parse().unwrap());
    }
    response
}

async fn token(State(fake): State<Arc<Fake>>, body: String) -> Response {
    let form = parse_form(&body);
    let granted = match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            fake.exchanged.fetch_add(1, Ordering::SeqCst);
            form.get("code").map(String::as_str) == Some(CODE)
        }
        Some("refresh_token") => !fake.revoked.load(Ordering::SeqCst),
        _ => false,
    };
    if !granted {
        return oauth_error("invalid_grant");
    }
    axum::Json(json!({
        "access_token": ACCESS_TOKEN,
        "token_type": "Bearer",
        "expires_in": 600,
        "refresh_token": REFRESH_TOKEN,
        "device_id": "device-1"
    }))
    .into_response()
}

async fn revoke(State(fake): State<Arc<Fake>>) -> StatusCode {
    fake.revokes.fetch_add(1, Ordering::SeqCst);
    StatusCode::OK
}

async fn guarded_profile(State(fake): State<Arc<Fake>>) -> Response {
    let mut held = fake.profile_held.subscribe();
    let _ = held.wait_for(|held| !held).await;
    if fake.revoked.load(Ordering::SeqCst) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let manual_accounts = *fake.manual_accounts.lock().unwrap();
    let mut profile = profile_with(manual_accounts);
    profile["user"]["avatar"] = json!(*fake.avatar.lock().unwrap());
    axum::Json(profile).into_response()
}

async fn picture(State(fake): State<Arc<Fake>>, Path(id): Path<String>) -> Response {
    fake.pictures.fetch_add(1, Ordering::SeqCst);
    if fake.revoked.load(Ordering::SeqCst) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if id != USER_ID {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg".to_owned()),
            (header::ETAG, format!("\"{AVATAR}\"")),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable".to_owned(),
            ),
        ],
        AVATAR_BYTES,
    )
        .into_response()
}

async fn guarded_credentials(State(fake): State<Arc<Fake>>, id: Path<String>) -> Response {
    if fake.revoked.load(Ordering::SeqCst) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    credentials(id).await.into_response()
}

impl SigninServer {
    pub async fn start(replies: Vec<(u16, Value, Option<u64>)>) -> SigninServer {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let fake = Arc::new(Fake {
            issuer: format!("http://{}", listener.local_addr().unwrap()),
            replies: Mutex::new(replies.into()),
            answers: Mutex::new(Vec::new()),
            held: watch::Sender::new(false),
            profile_held: watch::Sender::new(false),
            discovered: AtomicUsize::new(0),
            revoked: AtomicBool::new(false),
            revokes: AtomicUsize::new(0),
            exchanged: AtomicUsize::new(0),
            manual_accounts: Mutex::new("allow"),
            only: Mutex::new(None),
            pictures: AtomicUsize::new(0),
            avatar: Mutex::new(AVATAR.to_owned()),
        });
        let app = Router::new()
            .route("/.well-known/hail", get(document))
            .route("/oauth/challenge", post(challenge))
            .route("/oauth/token", post(token))
            .route("/oauth/revoke", post(revoke))
            .route("/api/v1/me/profile", get(guarded_profile))
            .route(
                "/api/v1/me/accounts/{id}/credentials",
                post(guarded_credentials),
            )
            .route("/api/v1/users/{id}/avatar", get(picture))
            .with_state(Arc::clone(&fake));
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        SigninServer { fake, task }
    }

    pub fn issuer(&self) -> &str {
        &self.fake.issuer
    }

    pub fn advertise_only(&self, ids: &[&str]) {
        *self.fake.only.lock().unwrap() = Some(ids.iter().map(|id| (*id).to_owned()).collect());
    }

    pub fn hold_discovery(&self, held: bool) {
        self.fake.held.send_replace(held);
    }

    pub fn hold_profile(&self, held: bool) {
        self.fake.profile_held.send_replace(held);
    }

    pub fn push(&self, reply: (u16, Value, Option<u64>)) {
        self.fake.replies.lock().unwrap().push_back(reply);
    }
}

pub struct FakeBrowser {
    issuer: String,
    pub answering: AtomicBool,
    pub opened: Mutex<Vec<Url>>,
}

impl FakeBrowser {
    pub fn new(issuer: &str, answering: bool) -> Arc<FakeBrowser> {
        Arc::new(FakeBrowser {
            issuer: issuer.to_owned(),
            answering: AtomicBool::new(answering),
            opened: Mutex::new(Vec::new()),
        })
    }
}

fn call_back(port: u16, head: String) {
    if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port))
        && stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .is_ok()
        && stream.write_all(head.as_bytes()).is_ok()
    {
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
    }
}

impl BrowserOpener for FakeBrowser {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        self.opened.lock().unwrap().push(url.clone());
        if self.answering.load(Ordering::SeqCst) {
            let (port, head) = self.callback(url);
            std::thread::spawn(move || call_back(port, head));
        }
        Ok(())
    }
}

impl FakeBrowser {
    pub fn deliver(&self, url: &Url) {
        let (port, head) = self.callback(url);
        call_back(port, head);
    }

    fn callback(&self, url: &Url) -> (u16, String) {
        let params = parse_form(url.query().unwrap_or_default());
        let redirect = Url::parse(&params["redirect_uri"]).unwrap();
        let port = redirect.port().unwrap();
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("code", CODE)
            .append_pair("state", &params["state"])
            .append_pair("iss", &self.issuer)
            .finish();
        let head = format!(
            "GET /cb?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        );
        (port, head)
    }
}

pub fn discover(address: &str) -> Request {
    request(json!({ "cmd": "signin_discover", "args": { "address": address } }))
}

pub fn choose(method: &str) -> Request {
    request(json!({ "cmd": "signin_choose_method", "args": { "methodId": method } }))
}

pub fn answer(step: &str, values: &[(&str, &str)]) -> Request {
    let values: serde_json::Map<String, Value> = values
        .iter()
        .map(|(name, value)| ((*name).to_owned(), json!(value)))
        .collect();
    request(json!({ "cmd": "signin_answer", "args": { "stepId": step, "values": values } }))
}

pub fn bare(command: &str) -> Request {
    request(json!({ "cmd": command }))
}

pub fn has_registered_line(state: &WireState) -> bool {
    state.accounts.iter().any(|account| {
        account.kind == AccountKind::Provisioned && account.status == AccountStatusWire::Registered
    })
}

pub fn signed_in(state: &WireState) -> bool {
    state.session.kind == SessionKind::SignedIn
        && state.sign_in.step == SignInStep::Address
        && has_registered_line(state)
}

pub async fn sign_in(
    client: &Client,
    stream: &mut Subscription,
    mirror: &mut Mirror,
    issuer: &str,
) -> WireState {
    assert_eq!(client.execute(discover(issuer)).await, Ok(Value::Null));
    assert_eq!(client.execute(choose("local")).await, Ok(Value::Null));
    let login = answer(
        "credentials",
        &[("username", "alice@example.org"), ("password", PASSWORD)],
    );
    assert_eq!(client.execute(login).await, Ok(Value::Null));
    until(stream, mirror, signed_in).await
}
