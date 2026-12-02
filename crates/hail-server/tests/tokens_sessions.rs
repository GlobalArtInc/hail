mod common;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::http::{StatusCode, header};
use hail_server::store::{devices, users};
use serde_json::json;
use tokens_support::{
    DESKTOP_CLIENT, Harness, api_request, assert_invalid_token, code_form, issued, send,
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn devices_are_reused_only_by_their_user_while_active() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let bob = harness.user("bob@own.test").await;

    let first = harness.sign_in(ada, None).await;
    let device = first.device_id.clone().unwrap();
    let again = harness.sign_in(ada, Some(&device)).await;
    assert_eq!(again.device_id.as_deref(), Some(device.as_str()));
    assert_invalid_token(&harness.device(&first.access).await);
    let audit = harness.audit_text().await;
    assert_eq!(
        audit.matches("device_session_replaced").count(),
        1,
        "{audit}"
    );
    assert_eq!(harness.device(&again.access).await.status, StatusCode::OK);

    let foreign = harness.sign_in(bob, Some(&device)).await;
    assert_ne!(foreign.device_id.as_deref(), Some(device.as_str()));
    let unknown = harness.sign_in(ada, Some("not-a-device")).await;
    assert_ne!(unknown.device_id.as_deref(), Some(device.as_str()));

    let device_id = Uuid::parse_str(&device).unwrap();
    devices::revoke(&harness.pool, &harness.scope, device_id)
        .await
        .unwrap();
    let after_revoke = harness.sign_in(ada, Some(&device)).await;
    assert_ne!(after_revoke.device_id.as_deref(), Some(device.as_str()));
    let stored = devices::find(&harness.pool, &harness.scope, device_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, devices::DeviceStatus::Revoked);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_revoked_device_or_disabled_user_gets_401_on_the_next_request() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    assert_eq!(
        harness.device(&signed_in.access).await.status,
        StatusCode::OK
    );
    let device_id = Uuid::parse_str(signed_in.device_id.as_deref().unwrap()).unwrap();
    devices::revoke(&harness.pool, &harness.scope, device_id)
        .await
        .unwrap();
    assert_invalid_token(&harness.device(&signed_in.access).await);

    let bob = harness.user("bob@own.test").await;
    let signed_in = harness.sign_in(bob, None).await;
    users::disable(&harness.pool, &harness.scope, bob)
        .await
        .unwrap();
    assert_invalid_token(&harness.device(&signed_in.access).await);

    let cy = harness.user("cy@own.test").await;
    let signed_in = harness.sign_in(cy, None).await;
    sqlx::query("update device set status = 'revoked', revoked_at = now() where id = $1")
        .bind(Uuid::parse_str(signed_in.device_id.as_deref().unwrap()).unwrap())
        .execute(&harness.pool)
        .await
        .unwrap();
    assert_invalid_token(&harness.device(&signed_in.access).await);

    let dee = harness.user("dee@own.test").await;
    let signed_in = harness.sign_in(dee, None).await;
    sqlx::query("update app_user set status = 'disabled' where id = $1")
        .bind(dee)
        .execute(&harness.pool)
        .await
        .unwrap();
    assert_invalid_token(&harness.device(&signed_in.access).await);

    let metrics = String::from_utf8(harness.tokens.metrics().render().unwrap()).unwrap();
    for (reason, count) in [("session", 2), ("device", 1), ("user", 1)] {
        assert!(
            metrics.contains(&format!(
                r#"hail_token_rejections_total{{endpoint="api",reason="{reason}"}} {count}"#
            )),
            "{reason}: {metrics}"
        );
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn app_clients_need_hail_client_and_console_sessions_have_no_device() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let (code, verifier) = harness.code(ada, "hail-desktop", None, None).await;
    let without = harness.exchange(&code, &verifier, None).await;
    assert_eq!(without.status, StatusCode::BAD_REQUEST);
    assert_eq!(without.body["error"], "invalid_request");
    let with = harness
        .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
        .await;
    assert_eq!(with.status, StatusCode::OK, "{}", with.summary());
    let desktop = issued(&with);
    let missing = send(
        &harness.router,
        api_request("GET", &desktop.access, None, None),
    )
    .await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    assert_eq!(missing.body["code"], "invalid_request");

    let (code, verifier) = harness
        .code(ada, "hail-console", Some("ignored"), None)
        .await;
    let console = harness
        .post(
            "/oauth/token",
            &code_form("hail-console", &code, &verifier, None),
            None,
        )
        .await;
    assert_eq!(console.status, StatusCode::OK, "{}", console.summary());
    assert!(console.body.get("device_id").is_none());
    let console = issued(&console);
    let shown = send(
        &harness.router,
        api_request("GET", &console.access, None, None),
    )
    .await;
    assert_eq!(shown.status, StatusCode::NOT_FOUND);
    assert_eq!(shown.body["code"], "no_device");
    assert_eq!(
        shown.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let put = send(
        &harness.router,
        api_request("PUT", &console.access, None, Some(json!({}))),
    )
    .await;
    assert_eq!(put.status, StatusCode::NOT_FOUND);
    harness.finish().await;
}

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
async fn tokens_codes_and_verifiers_never_reach_logs_or_debug_output() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let (code, verifier) = harness.code(ada, "hail-desktop", None, None).await;
    let reply = harness
        .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
        .await;
    let first = issued(&reply);
    harness
        .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
        .await;
    let signed_in = harness.sign_in(ada, None).await;
    let second = issued(&harness.refresh(&signed_in.refresh).await);
    harness.refresh(&signed_in.refresh).await;
    harness.device(&second.access).await;

    let grant = hail_proto::auth::AuthorizationCodeGrant {
        client_id: hail_proto::auth::ClientId::Desktop,
        code: code.clone(),
        code_verifier: hail_proto::Secret::new(verifier.clone()),
        redirect_uri: None,
    };
    let error = harness
        .tokens
        .exchange_code(&grant, None)
        .await
        .unwrap_err();
    let printed = format!(
        "{:?} {error} {error:?} {:?}",
        hail_server::tokens::IssuedTokens {
            access_token: hail_proto::Secret::new(first.access.clone()),
            refresh_token: hail_proto::Secret::new(first.refresh.clone()),
            expires_in: 600,
            device_id: None,
        },
        grant,
    );
    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("refresh token presented again"),
        "the reuse warning was not logged"
    );
    for secret in [
        code.expose(),
        verifier.as_str(),
        &first.access,
        &first.refresh,
        &signed_in.access,
        &signed_in.refresh,
        &second.access,
        &second.refresh,
    ] {
        assert!(!logs.contains(secret), "a secret reached the logs");
        assert!(!printed.contains(secret), "a secret reached debug output");
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_device_update_whose_body_stops_arriving_is_answered_with_408() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    let (address, mut servers) = tokens_support::serve_router(harness.router.clone()).await;
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!(
        "PUT /api/v1/me/device HTTP/1.1\r\nhost: localhost\r\nauthorization: Bearer {}\r\nhail-client: {DESKTOP_CLIENT}\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{{\"model\":",
        signed_in.access
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut response = vec![0; 2048];
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        stream.read(&mut response),
    )
    .await
    .expect("the server kept waiting for the body")
    .unwrap();
    let text = String::from_utf8_lossy(&response[..read]).to_string();
    assert!(text.starts_with("HTTP/1.1 408"), "{text}");
    assert!(text.contains("body_timeout"), "{text}");
    servers.shut_down(std::time::Duration::from_secs(1)).await;
    harness.finish().await;
}
