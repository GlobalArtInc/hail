use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use hail_server::config::DiscoveryConfig;
use hail_server::discovery::DiscoveryState;
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

fn router(issuer: &str) -> Router {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    http::main_router(
        AppState {
            pool,
            metrics: Arc::new(Metrics::new().unwrap()),
            readiness: Arc::new(Readiness::new()),
            discovery: DiscoveryState::without_methods(DiscoveryConfig::new(
                issuer.parse().unwrap(),
            )),
        },
        true,
    )
}

async fn send(router: &Router, method: Method, path: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

fn header_of(headers: &HeaderMap, name: header::HeaderName) -> &str {
    headers.get(name).unwrap().to_str().unwrap()
}

#[tokio::test]
async fn the_root_is_a_html_page_without_the_database() {
    let router = router("https://hail.example.com");
    let (status, headers, body) = send(&router, Method::GET, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header_of(&headers, header::CONTENT_TYPE),
        "text/html; charset=utf-8"
    );
    assert!(body.contains("<h1>Hail</h1>"));
    assert!(body.contains("This is a Hail server."));
    assert!(body.contains("<code>https://hail.example.com</code>"));
    assert!(body.contains("Open the Hail app and enter this server address to sign in."));
    assert!(!body.contains("<script"));
}

#[tokio::test]
async fn the_page_carries_the_security_headers() {
    let router = router("https://hail.example.com");
    let (_, headers, _) = send(&router, Method::GET, "/").await;
    assert_eq!(
        header_of(&headers, header::CONTENT_SECURITY_POLICY),
        "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    assert_eq!(
        header_of(&headers, header::X_CONTENT_TYPE_OPTIONS),
        "nosniff"
    );
    assert_eq!(header_of(&headers, header::REFERRER_POLICY), "no-referrer");
    assert_eq!(header_of(&headers, header::CACHE_CONTROL), "no-cache");
}

#[tokio::test]
async fn the_page_links_the_console_and_the_discovery_document() {
    let router = router("https://hail.example.com");
    let (_, _, body) = send(&router, Method::GET, "/").await;
    assert!(body.contains("<a href=\"/console/sign-in\">Administration console</a>"));
    assert!(body.contains("<a href=\"/.well-known/hail\">Server discovery document</a>"));
}

#[tokio::test]
async fn markup_characters_in_the_issuer_are_escaped() {
    let router = router("https://hail.example.com/a&b'c");
    let (_, _, body) = send(&router, Method::GET, "/").await;
    assert!(body.contains("<code>https://hail.example.com/a&amp;b&#39;c</code>"));
    assert!(!body.contains("a&b'c"));
}

#[tokio::test]
async fn head_answers_without_a_body_and_other_methods_are_refused() {
    let router = router("https://hail.example.com");
    let (status, headers, body) = send(&router, Method::HEAD, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header_of(&headers, header::CONTENT_TYPE),
        "text/html; charset=utf-8"
    );
    assert!(body.is_empty());
    let (status, _, _) = send(&router, Method::POST, "/").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn the_root_is_counted_under_its_own_route_and_closed_while_starting() {
    let router = router("https://hail.example.com");
    send(&router, Method::GET, "/").await;
    let (_, _, metrics) = send(&router, Method::GET, "/metrics").await;
    assert!(metrics.contains(r#"hail_http_requests_total{code="200",route="/"} 1"#));
    let gated = http::closed_until_serving(router, Arc::new(Readiness::new()));
    let (status, headers, _) = send(&gated, Method::GET, "/").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(header_of(&headers, header::RETRY_AFTER), "5");
}

#[cfg(not(feature = "console-embed"))]
#[tokio::test]
async fn without_the_embedded_console_its_paths_are_not_found() {
    let router = router("https://hail.example.com");
    for path in [
        "/console",
        "/console/",
        "/console/users",
        "/console/index.html",
    ] {
        let (status, _, _) = send(&router, Method::GET, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}
