#![allow(dead_code)]

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_proto::auth::ClientId;
use hail_server::admin::{
    CALLBACK_PATH, DEFAULT_COOKIE_NAME, SESSION_PATH, SIGN_IN_COOKIE_NAME, SIGN_IN_PATH,
};
use hail_server::store::admin_roles::{self, AdminRole};
use hail_server::tokens::CodeParams;
use url::Url;
use uuid::Uuid;

use crate::tokens_support::{Harness, ISSUER, Reply, send};

pub const ORIGIN: &str = ISSUER;
pub const CALLBACK_URL: &str = "https://hail.example.com/console/callback";

pub struct Pending {
    pub cookie: String,
    pub state: String,
    pub challenge: String,
    pub redirect_uri: String,
}

pub struct Console {
    pub cookie: String,
    pub csrf: String,
}

impl Console {
    pub fn secret(&self) -> &str {
        self.cookie.split_once('=').map(|(_, value)| value).unwrap()
    }
}

pub fn set_cookie(reply: &Reply, name: &str) -> Option<String> {
    reply
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .find(|value| value.starts_with(&format!("{name}=")))
}

fn pair(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().to_owned()
}

pub fn request(method: Method, path: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::empty()).unwrap()
}

pub fn unsafe_headers<'a>(cookie: &'a str, csrf: Option<&'a str>) -> Vec<(&'a str, &'a str)> {
    let mut headers = vec![
        ("cookie", cookie),
        ("origin", ORIGIN),
        ("sec-fetch-site", "same-origin"),
    ];
    if let Some(csrf) = csrf {
        headers.push(("X-CSRF-Token", csrf));
    }
    headers
}

pub async fn start(h: &Harness) -> Pending {
    let reply = send(&h.router, request(Method::GET, SIGN_IN_PATH, &[])).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.summary());
    let location = Url::parse(ORIGIN)
        .unwrap()
        .join(reply.headers[header::LOCATION].to_str().unwrap())
        .unwrap();
    let value = |name: &str| {
        location
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
            .unwrap()
    };
    Pending {
        cookie: pair(&set_cookie(&reply, SIGN_IN_COOKIE_NAME).unwrap()),
        state: value("state"),
        challenge: value("code_challenge"),
        redirect_uri: value("redirect_uri"),
    }
}

pub async fn console_code(h: &Harness, user: Uuid, pending: &Pending) -> String {
    let code = h
        .tokens
        .issue_code(&CodeParams {
            client_id: ClientId::Console,
            user_id: user,
            code_challenge: pending.challenge.clone(),
            device_id: None,
            redirect_uri: Some(pending.redirect_uri.clone()),
        })
        .await
        .unwrap();
    code.expose().to_owned()
}

pub async fn callback(h: &Harness, pending: &Pending, code: &str, state: &str) -> Reply {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("code", code)
        .append_pair("state", state)
        .finish();
    let path = format!("{CALLBACK_PATH}?{query}");
    send(
        &h.router,
        request(Method::GET, &path, &[("cookie", &pending.cookie)]),
    )
    .await
}

pub async fn session_cookie(h: &Harness, user: Uuid) -> String {
    let pending = start(h).await;
    let code = console_code(h, user, &pending).await;
    let reply = callback(h, &pending, &code, &pending.state).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.summary());
    pair(&set_cookie(&reply, DEFAULT_COOKIE_NAME).unwrap())
}

pub async fn get_session(h: &Harness, cookie: &str) -> Reply {
    send(
        &h.router,
        request(Method::GET, SESSION_PATH, &[("cookie", cookie)]),
    )
    .await
}

pub async fn sign_in(h: &Harness, user: Uuid) -> Console {
    let cookie = session_cookie(h, user).await;
    let reply = get_session(h, &cookie).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    Console {
        cookie,
        csrf: reply.body["csrf_token"].as_str().unwrap().to_owned(),
    }
}

pub async fn admin(h: &Harness, email: &str) -> Uuid {
    let user = h.user(email).await;
    admin_roles::grant(&h.pool, &h.scope, user, AdminRole::Admin)
        .await
        .unwrap();
    user
}

pub async fn demoted(h: &Harness, email: &str) -> String {
    let user = admin(h, email).await;
    let cookie = session_cookie(h, user).await;
    admin_roles::revoke(&h.pool, &h.scope, user, AdminRole::Admin)
        .await
        .unwrap();
    cookie
}

pub fn assert_problem(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(reply.status, status, "{}", reply.summary());
    assert_eq!(reply.body["code"], code, "{}", reply.summary());
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let request_id = reply.body["request_id"].as_str().unwrap();
    assert!(Uuid::parse_str(request_id).is_ok(), "{request_id}");
}

pub fn assert_no_store(reply: &Reply) {
    assert_eq!(
        reply
            .headers
            .get(header::CACHE_CONTROL)
            .map(|value| value.as_bytes()),
        Some(b"no-store".as_slice()),
        "status {}",
        reply.status
    );
}

pub async fn live_console_sessions(h: &Harness) -> i64 {
    sqlx::query_scalar(
        "select count(*) from session where console_secret_hash is not null and revoked_at is null",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap()
}
