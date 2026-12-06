mod common;
mod directory_support;
mod profile_support;
mod tokens_support;

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use directory_support::{person, search};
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
async fn the_search_text_reaches_neither_logs_nor_metrics() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let h = Harness::new(4).await;
    let ada = person(&h, "ada@own.test", Some("Quixotically Zanzibar"), json!({})).await;
    let access = h.sign_in(ada, None).await.access;
    let marker = "zanzibar";
    for query in [
        format!("q={marker}"),
        format!("q={marker}x&limit=1"),
        "q=za".to_owned(),
        format!("q={marker}%00"),
        format!("q={}", marker.repeat(9)),
        format!("q={marker}&cursor=garbage"),
    ] {
        search(&h, &access, &query).await;
    }
    let metrics = send(
        &h.router,
        Request::get("/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(metrics.status, StatusCode::OK);
    assert!(metrics.raw().contains("/api/v1/directory"));
    assert!(!metrics.raw().to_lowercase().contains(marker));
    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("app_user"), "no statements were logged");
    assert!(
        !logs.to_lowercase().contains(marker),
        "the search text reached the logs"
    );
    h.finish().await;
}
