mod common;
mod profile_support;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use hail_server::store::users::{self, NewUser};
use profile_support::{etag, fetch, get};
use serde_json::json;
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
async fn the_name_and_email_in_the_profile_reach_neither_logs_nor_metrics() {
    let h = Harness::new(4).await;
    let new = NewUser {
        email: "quixotic.zanzibar@own.test".to_owned(),
        display_name: Some("Quixotically Zanzibar".to_owned()),
        attributes: json!({}),
        must_change_password: false,
        dev_seeded: false,
    };
    let ada = users::create(&h.pool, &h.scope, &new).await.unwrap().id;
    let access = h.sign_in(ada, None).await.access;

    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let first = get(&h, &access).await;
    assert_eq!(first.status, StatusCode::OK);
    assert!(first.raw().contains("quixotic.zanzibar@own.test"));
    let tag = etag(&first);
    let again = fetch(&h, "GET", &access, &[("If-None-Match", &tag)]).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    let metrics = send(
        &h.router,
        Request::get("/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(metrics.status, StatusCode::OK);
    assert!(metrics.raw().contains("/api/v1/me/profile"));

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("app_user"), "no statements were logged");
    for marker in ["zanzibar", "quixotic"] {
        assert!(
            !logs.to_lowercase().contains(marker),
            "{marker} reached the logs"
        );
        assert!(
            !metrics.raw().to_lowercase().contains(marker),
            "{marker} reached the metrics"
        );
    }
    h.finish().await;
}
