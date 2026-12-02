use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use hail_server::config::DiscoveryConfig;
use hail_server::discovery::DiscoveryState;
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use hail_server::serve::{ConnectionLimits, Servers};
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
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
        discovery: DiscoveryState::without_methods(DiscoveryConfig::new(
            "https://hail.example.com".parse().unwrap(),
        )),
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

async fn start(router: Router, limits: ConnectionLimits) -> (Servers, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut servers = Servers::new(limits);
    servers.spawn(listener, router);
    (servers, port)
}

async fn read_until_closed(stream: &mut TcpStream) -> Vec<u8> {
    let mut response = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut response))
        .await
        .expect("connection was not closed in time");
    if let Err(error) = read {
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
    }
    response
}

async fn healthz_status(port: u16) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let response = read_until_closed(&mut stream).await;
    String::from_utf8_lossy(&response)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn healthcheck(config: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hail-server"))
        .arg("healthcheck")
        .env_clear()
        .env("HAIL_CONFIG", config)
        .output()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn healthcheck_needs_only_the_listen_address() {
    let router = http::main_router(state_without_database(), true);
    let (mut servers, port) = start(router, ConnectionLimits::default()).await;
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("hail.toml");
    std::fs::write(
        &config,
        format!("[server]\nlisten = \"0.0.0.0:{port}\"\n[log]\nlevel = \"info\"\n"),
    )
    .unwrap();

    let path = config.clone();
    let healthy = tokio::task::spawn_blocking(move || healthcheck(&path))
        .await
        .unwrap();
    assert_eq!(healthy.status.code(), Some(0), "{healthy:?}");
    assert!(healthy.stdout.is_empty() && healthy.stderr.is_empty());

    servers.shut_down(Duration::from_secs(5)).await;
    let unhealthy = tokio::task::spawn_blocking(move || healthcheck(&config))
        .await
        .unwrap();
    assert_eq!(unhealthy.status.code(), Some(1));
}

#[tokio::test]
async fn oversized_headers_are_rejected_and_the_server_keeps_serving() {
    let router = http::main_router(state_without_database(), true);
    let (_servers, port) = start(router, ConnectionLimits::default()).await;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut request = b"GET /healthz HTTP/1.1\r\nhost: x\r\nx-big: ".to_vec();
    request.extend(std::iter::repeat_n(b'a', 20 * 1024));
    request.extend(b"\r\n\r\n");
    if let Err(error) = stream.write_all(&request).await {
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
    }
    let response = read_until_closed(&mut stream).await;
    assert!(
        response.is_empty() || response.starts_with(b"HTTP/1.1 431"),
        "{}",
        String::from_utf8_lossy(&response)
    );
    assert_eq!(healthz_status(port).await, "HTTP/1.1 200 OK");
}

#[tokio::test]
async fn half_open_connection_is_closed_after_the_header_timeout() {
    let router = http::main_router(state_without_database(), true);
    let limits = ConnectionLimits {
        header_read_timeout: Duration::from_millis(200),
        ..ConnectionLimits::default()
    };
    let (_servers, port) = start(router, limits).await;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\n")
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let response = read_until_closed(&mut stream).await;
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!response.starts_with(b"HTTP/1.1 200"));
}

#[tokio::test]
async fn shutdown_timeout_aborts_a_stuck_request() {
    let router = Router::new().route(
        "/hang",
        axum::routing::get(std::future::pending::<&'static str>),
    );
    let (mut servers, port) = start(router, ConnectionLimits::default()).await;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
        .write_all(b"GET /hang HTTP/1.1\r\nhost: x\r\n\r\n")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let started = std::time::Instant::now();
    let finished = servers.shut_down(Duration::from_millis(300)).await;
    assert!(!finished);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(read_until_closed(&mut stream).await.is_empty());
}
