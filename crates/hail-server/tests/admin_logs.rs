mod admin_support;
mod common;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use admin_support::{
    admin, callback, console_code, get_session, request, set_cookie, start, unsafe_headers,
};
use axum::http::{Method, StatusCode};
use hail_server::admin::{DEFAULT_COOKIE_NAME, SESSION_PATH, SIGN_OUT_PATH};
use tokens_support::{Harness, send};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn console_secrets_never_reach_the_logs() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let pending = start(&h).await;
    let code = console_code(&h, ada, &pending).await;
    let reply = callback(&h, &pending, &code, &pending.state).await;
    let cookie = set_cookie(&reply, DEFAULT_COOKIE_NAME).unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let csrf = get_session(&h, &cookie).await.body["csrf_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let refused = send(
        &h.router,
        request(
            Method::POST,
            SIGN_OUT_PATH,
            &unsafe_headers(&cookie, Some("wrong")),
        ),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let replay = callback(&h, &pending, &code, &pending.state).await;
    assert_eq!(replay.status, StatusCode::BAD_REQUEST);
    let anonymous = send(&h.router, request(Method::GET, SESSION_PATH, &[])).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("console session opened"));
    assert!(logs.contains("console sign-in code rejected"));
    let secret = cookie.split_once('=').unwrap().1;
    let verifier = pending.cookie.split_once('.').unwrap().1;
    for value in [
        secret,
        csrf.as_str(),
        code.as_str(),
        &pending.state,
        verifier,
    ] {
        assert!(!logs.contains(value), "a console secret reached the logs");
    }
    h.finish().await;
}
