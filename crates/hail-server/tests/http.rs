use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use hail_server::http::{self, AppState};
use hail_server::metrics::Metrics;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

fn state_without_database() -> AppState {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    AppState {
        pool,
        metrics: Arc::new(Metrics::new().unwrap()),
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
    let router = http::main_router(state_without_database(), true);
    assert_eq!(get(&router, "/healthz").await.0, StatusCode::OK);
    assert_eq!(
        get(&router, "/readyz").await.0,
        StatusCode::SERVICE_UNAVAILABLE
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
