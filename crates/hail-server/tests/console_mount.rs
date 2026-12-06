mod common;
mod tokens_support;

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use hail_server::admin::{SIGN_IN_COOKIE_NAME, SIGN_OUT_PATH};
use hail_server::http;
use hail_server::spa::CONTENT_SECURITY_POLICY;
use hail_server::tokens::ManualClock;
use tokens_support::{app_state, lazy_pool, limits, router, secret_store, service_with};
use tower::ServiceExt;

fn main_router() -> Router {
    http::main_router(app_state(lazy_pool()), true)
}

fn app_router() -> Router {
    let pool = lazy_pool();
    let tokens = service_with(
        &pool,
        Arc::new(ManualClock::starting_now()),
        secret_store(&pool),
    );
    router(pool, tokens, limits(10, 10_000))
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
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

async fn get(router: &Router, path: &str) -> (StatusCode, HeaderMap, String) {
    send(router, Method::GET, path).await
}

fn is_index(body: &str) -> bool {
    body.contains("<div id=\"root\"></div>")
}

#[cfg(feature = "console-embed")]
#[tokio::test]
async fn both_routers_serve_the_embedded_console() {
    for router in [main_router(), app_router()] {
        for path in ["/console/", "/console/users/"] {
            let (status, headers, body) = get(&router, path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert!(is_index(&body), "{path}");
            assert_eq!(
                headers[header::CONTENT_SECURITY_POLICY],
                CONTENT_SECURITY_POLICY
            );
        }
    }
}

#[cfg(not(feature = "console-embed"))]
#[tokio::test]
async fn both_routers_mount_the_console_even_without_a_bundle() {
    for router in [main_router(), app_router()] {
        for path in ["/console/", "/console/users/"] {
            let (status, headers, body) = get(&router, path).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(body, "not found", "{path}");
            assert_eq!(
                headers[header::CONTENT_SECURITY_POLICY],
                CONTENT_SECURITY_POLICY
            );
        }
    }
}

#[tokio::test]
async fn the_sign_in_routes_win_over_the_console_files() {
    let router = app_router();
    let (status, headers, body) = get(&router, "/console/sign-in").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(
        headers[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/oauth/authorize?")
    );
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .starts_with(SIGN_IN_COOKIE_NAME)
    );
    assert!(!headers.contains_key(header::CONTENT_SECURITY_POLICY));
    assert!(!is_index(&body));
    let (status, headers, body) = get(&router, "/console/callback?code=a&state=b").await;
    assert!(status.is_client_error(), "{status}");
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .starts_with(SIGN_IN_COOKIE_NAME)
    );
    assert!(!headers.contains_key(header::CONTENT_SECURITY_POLICY));
    assert!(!is_index(&body));
}

#[tokio::test]
async fn sign_out_is_never_answered_by_the_console_files() {
    let router = app_router();
    for method in [Method::GET, Method::POST] {
        let (status, _, body) = send(&router, method.clone(), "/console/sign-out").await;
        assert!(status.is_client_error(), "{method} {status}");
        assert!(!is_index(&body), "{method}");
    }
    let (status, headers, body) = send(&router, Method::POST, SIGN_OUT_PATH).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert!(!headers.contains_key(header::CONTENT_SECURITY_POLICY));
    assert!(!is_index(&body));
}

#[tokio::test]
async fn the_console_headers_stay_on_the_console_routes() {
    for router in [main_router(), app_router()] {
        let (status, headers, _) = get(&router, "/nonexistent").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!headers.contains_key(header::CONTENT_SECURITY_POLICY));
        assert!(!headers.contains_key(header::X_CONTENT_TYPE_OPTIONS));
        assert!(!headers.contains_key("permissions-policy"));
    }
}
