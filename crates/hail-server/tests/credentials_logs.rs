mod common;
mod credentials_support;
mod profile_support;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use credentials_support::{
    PASSWORD, SHARED_PASSWORD, api, break_delivery_audit, delivered, fetch, line, refused,
    store_password,
};
use hail_server::secrets::{PURPOSE_SIGNING_KEY, PURPOSE_SIP_ACCOUNT};
use profile_support::{account, assign_user, server, set_server_settings};
use serde_json::json;
use tokens_support::Harness;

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
async fn passwords_never_reach_the_server_logs() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let good = line(&h, "sip:15@pbx.example", Some(PASSWORD)).await;
    let signing = line(&h, "sip:16@pbx.example", None).await;
    store_password(&h, signing, PURPOSE_SIGNING_KEY, SHARED_PASSWORD.as_bytes()).await;
    let old = server(&h, "old.example").await;
    set_server_settings(&h, old, json!({"transport": "quic"})).await;
    let broken = account(&h, old, "sip:17@old.example").await;
    store_password(&h, broken, PURPOSE_SIP_ACCOUNT, PASSWORD.as_bytes()).await;
    for (position, id) in [good, signing, broken].into_iter().enumerate() {
        assign_user(&h, id, ada, position as i32).await;
    }
    let access = h.sign_in(ada, None).await.access;
    delivered(&fetch(&api, &access, good).await);
    let reply = fetch(&api, &access, signing).await;
    refused(&reply, StatusCode::INTERNAL_SERVER_ERROR, "internal");
    let unusable = fetch(&api, &access, broken).await;
    refused(&unusable, StatusCode::CONFLICT, "account_unusable");
    break_delivery_audit(&h).await;
    let withheld = fetch(&api, &access, good).await;
    refused(&withheld, StatusCode::SERVICE_UNAVAILABLE, "unavailable");

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("the password of an account cannot be read"));
    assert!(logs.contains("cannot audit a credential delivery"));
    assert_eq!(logs.matches(" WARN ").count(), 1);
    assert!(logs.contains("an account cannot be used"));
    for secret in [PASSWORD, SHARED_PASSWORD] {
        assert!(!logs.contains(secret), "a password reached the logs");
    }
    drop(api);
    h.finish().await;
}
