use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

fn state_without_database() -> AppState {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    AppState {
        pool,
        metrics: Arc::new(Metrics::new().unwrap()),
        readiness: Arc::new(Readiness::new()),
    }
}

async fn get(router: &Router, path: &str) -> (StatusCode, String) {
    let response = router
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn healthz_does_not_need_the_database_but_readyz_does() {
    let state = state_without_database();
    let router = http::main_router(state.clone(), true);
    assert_eq!(get(&router, "/healthz").await.0, StatusCode::OK);
    assert_eq!(
        get(&router, "/readyz").await,
        (StatusCode::SERVICE_UNAVAILABLE, "starting".to_owned())
    );
    state.readiness.set_serving();
    assert_eq!(
        get(&router, "/readyz").await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "database unavailable".to_owned()
        )
    );
}

#[tokio::test]
async fn metrics_count_requests_by_route_and_code() {
    let router = http::main_router(state_without_database(), true);
    get(&router, "/healthz").await;
    get(&router, "/readyz").await;
    get(&router, "/no-such-route").await;
    let (status, body) = get(&router, "/metrics").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(r#"hail_http_requests_total{code="200",route="/healthz"} 1"#));
    assert!(body.contains(r#"hail_http_requests_total{code="503",route="/readyz"} 1"#));
    assert!(body.contains(r#"hail_http_requests_total{code="404",route="unmatched"} 1"#));
    assert!(body.contains(r#"hail_http_request_duration_seconds_count{route="/healthz"} 1"#));
    assert!(body.contains(r#"hail_db_pool_connections{state="total"}"#));
}

#[tokio::test]
async fn metrics_move_to_their_own_router_when_configured() {
    let state = state_without_database();
    let main = http::main_router(state.clone(), false);
    let separate = http::metrics_router(state);
    assert_eq!(get(&main, "/metrics").await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&separate, "/metrics").await.0, StatusCode::OK);
    assert_eq!(get(&separate, "/healthz").await.0, StatusCode::NOT_FOUND);
}

async fn answer_once(listener: TcpListener, response: &'static str) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = [0_u8; 1024];
    let _read = stream.read(&mut request).await.unwrap();
    stream.write_all(response.as_bytes()).await.unwrap();
}

fn healthcheck(port: u16) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hail-server"))
        .arg("healthcheck")
        .env_clear()
        .env(
            "HAIL_DATABASE_URL",
            "postgres://hail:secret_7d2@127.0.0.1:1/hail",
        )
        .env("HAIL_SERVER_LISTEN", format!("0.0.0.0:{port}"))
        .output()
        .unwrap()
}

#[tokio::test]
async fn healthcheck_exits_0_on_200_and_1_otherwise() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(answer_once(
        listener,
        "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
    ));
    let healthy = tokio::task::spawn_blocking(move || healthcheck(port))
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(healthy.status.code(), Some(0));
    assert!(healthy.stdout.is_empty() && healthy.stderr.is_empty());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(answer_once(
        listener,
        "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    ));
    let unhealthy = tokio::task::spawn_blocking(move || healthcheck(port))
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(unhealthy.status.code(), Some(1));
    let stderr = String::from_utf8(unhealthy.stderr).unwrap();
    assert!(stderr.contains("503"));
    assert!(!stderr.contains("secret_7d2"));
}
