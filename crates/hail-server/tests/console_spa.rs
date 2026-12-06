use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::Redirect;
use axum::routing::get;
use hail_server::spa::{self, Assets, CONTENT_SECURITY_POLICY, PERMISSIONS_POLICY};
use tower::ServiceExt;

const INDEX: &[u8] = b"<!doctype html><html><head><script type=\"module\" src=\"/console/assets/index-CK8CmeNq.js\"></script></head><body><div id=\"root\"></div></body></html>";
const SCRIPT: &[u8] = b"console.log(1)";
const ICON: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

fn router() -> Router {
    spa::routes(Arc::new(Assets::new([
        ("index.html".to_owned(), INDEX),
        ("assets/index-CK8CmeNq.js".to_owned(), SCRIPT),
        ("favicon.svg".to_owned(), ICON),
    ])))
}

async fn send_with(
    router: &Router,
    method: Method,
    path: &str,
    if_none_match: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(tag) = if_none_match {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, headers, body.to_vec())
}

async fn get_path(router: &Router, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    send_with(router, Method::GET, path, None).await
}

fn value(headers: &HeaderMap, name: header::HeaderName) -> &str {
    headers.get(name).unwrap().to_str().unwrap()
}

fn assert_secured(headers: &HeaderMap) {
    assert_eq!(
        value(headers, header::CONTENT_SECURITY_POLICY),
        CONTENT_SECURITY_POLICY
    );
    assert_eq!(value(headers, header::X_CONTENT_TYPE_OPTIONS), "nosniff");
    assert_eq!(value(headers, header::REFERRER_POLICY), "no-referrer");
    assert_eq!(
        headers.get("permissions-policy").unwrap(),
        PERMISSIONS_POLICY
    );
}

#[test]
fn the_policy_allows_only_own_scripts_and_styles_and_no_framing() {
    assert_eq!(
        CONTENT_SECURITY_POLICY,
        "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
    );
    let directives: Vec<&str> = CONTENT_SECURITY_POLICY.split("; ").collect();
    for required in [
        "default-src 'self'",
        "script-src 'self'",
        "style-src 'self'",
        "object-src 'none'",
        "base-uri 'none'",
        "frame-ancestors 'none'",
    ] {
        assert!(directives.contains(&required), "{required}");
    }
    assert!(!CONTENT_SECURITY_POLICY.contains("unsafe"));
    assert!(!CONTENT_SECURITY_POLICY.contains('*'));
    assert!(!CONTENT_SECURITY_POLICY.contains("data:"));
    assert!(
        PERMISSIONS_POLICY
            .split(", ")
            .all(|feature| feature.ends_with("=()"))
    );
}

#[tokio::test]
async fn the_console_root_serves_the_index_that_is_revalidated() {
    let router = router();
    for path in ["/console", "/console/", "/console/index.html"] {
        let (status, headers, body) = get_path(&router, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, INDEX);
        assert_eq!(
            value(&headers, header::CONTENT_TYPE),
            "text/html; charset=utf-8"
        );
        assert_eq!(value(&headers, header::CACHE_CONTROL), "no-cache");
        assert!(value(&headers, header::ETAG).starts_with('"'));
        assert_secured(&headers);
    }
}

#[tokio::test]
async fn hashed_assets_are_immutable_and_other_files_revalidated() {
    let router = router();
    let (status, headers, body) = get_path(&router, "/console/assets/index-CK8CmeNq.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, SCRIPT);
    assert_eq!(
        value(&headers, header::CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        value(&headers, header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );
    assert_secured(&headers);
    let (status, headers, _) = get_path(&router, "/console/favicon.svg").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value(&headers, header::CONTENT_TYPE), "image/svg+xml");
    assert_eq!(value(&headers, header::CACHE_CONTROL), "no-cache");
}

#[tokio::test]
async fn a_matching_etag_answers_not_modified() {
    let router = router();
    let (_, headers, _) = get_path(&router, "/console/").await;
    let tag = value(&headers, header::ETAG).to_owned();
    let (status, headers, body) = send_with(&router, Method::GET, "/console/", Some(&tag)).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(value(&headers, header::ETAG), tag);
    assert_eq!(value(&headers, header::CACHE_CONTROL), "no-cache");
    assert_secured(&headers);
    let (status, _, _) = send_with(&router, Method::GET, "/console/", Some("\"other\"")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send_with(
        &router,
        Method::GET,
        "/console/assets/index-CK8CmeNq.js",
        Some(&tag),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn extensionless_paths_fall_back_to_the_index() {
    let router = router();
    for path in [
        "/console/users",
        "/console/users/",
        "/console/users/0190a1b2-7c3d",
        "/console/a?b=c",
    ] {
        let (status, headers, body) = get_path(&router, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, INDEX);
        assert_eq!(value(&headers, header::CACHE_CONTROL), "no-cache");
    }
}

#[tokio::test]
async fn missing_files_reserved_paths_and_foreign_prefixes_are_not_found() {
    let router = router();
    for path in [
        "/console/missing.js",
        "/console/assets/missing.js",
        "/console/assets/index-CK8CmeNq",
        "/console/sign-in",
        "/console/callback",
        "/console/sign-out",
        "/console/session",
        "/console/api/v1/admin/session",
        "/consoles",
        "/consolex/index.html",
        "/api/v1/admin/session",
        "/index.html",
    ] {
        let (status, _, body) = get_path(&router, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_ne!(body, INDEX, "{path}");
    }
    let (_, headers, _) = get_path(&router, "/console/missing.js").await;
    assert_secured(&headers);
}

#[tokio::test]
async fn traversal_attempts_are_not_found() {
    let router = router();
    for path in [
        "/console/..",
        "/console/../metrics",
        "/console/assets/../index.html",
        "/console/assets/..",
        "/console/./index.html",
        "/console/%2e%2e",
        "/console/%2E%2E/index.html",
        "/console/assets%2f..%2findex.html",
        "/console/assets%5c..%5cindex.html",
        "/console/%5c..",
        "/console/index.html%00",
        "/console/%00",
        "/console//index.html",
        "/console/.env",
    ] {
        let (status, _, body) = get_path(&router, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_ne!(body, INDEX, "{path}");
    }
}

#[tokio::test]
async fn head_answers_without_a_body_and_writes_are_refused() {
    let router = router();
    let (status, headers, body) = send_with(&router, Method::HEAD, "/console/", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(
        value(&headers, header::CONTENT_TYPE),
        "text/html; charset=utf-8"
    );
    assert!(headers.contains_key(header::ETAG));
    assert_secured(&headers);
    let (status, _, _) = send_with(&router, Method::HEAD, "/console/sign-in", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send_with(&router, Method::POST, "/console/", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn the_sign_in_route_keeps_precedence_over_the_console_files() {
    let router: Router = Router::new()
        .route("/console/sign-in", get(|| async { Redirect::to("/oauth") }))
        .merge(router());
    let (status, headers, _) = get_path(&router, "/console/sign-in").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(!headers.contains_key(header::CONTENT_SECURITY_POLICY));
}

#[tokio::test]
async fn an_empty_bundle_serves_nothing() {
    let router: Router = spa::routes(Arc::new(Assets::default()));
    for path in ["/console", "/console/", "/console/users"] {
        let (status, _, _) = get_path(&router, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[cfg(not(feature = "console-embed"))]
#[test]
fn without_the_feature_nothing_is_embedded() {
    assert!(Assets::embedded().is_empty());
}

#[cfg(feature = "console-embed")]
#[tokio::test]
async fn the_embedded_index_and_every_file_it_references_are_served() {
    let router: Router = spa::routes(Assets::embedded());
    let (status, _, body) = get_path(&router, "/console/").await;
    assert_eq!(status, StatusCode::OK);
    let index = String::from_utf8(body).unwrap();
    assert!(index.contains("<div id=\"root\"></div>"));
    let references: Vec<&str> = index
        .split('"')
        .filter(|part| part.starts_with("/console/assets/"))
        .collect();
    assert!(
        references
            .iter()
            .any(|reference| reference.ends_with(".js"))
    );
    assert!(
        references
            .iter()
            .any(|reference| reference.ends_with(".css"))
    );
    for reference in references {
        let (status, headers, _) = get_path(&router, reference).await;
        assert_eq!(status, StatusCode::OK, "{reference}");
        assert_eq!(
            value(&headers, header::CACHE_CONTROL),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            value(&headers, header::CONTENT_TYPE),
            expected_type(reference),
            "{reference}"
        );
    }
}

#[cfg(feature = "console-embed")]
fn expected_type(reference: &str) -> &'static str {
    let extension = reference
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension);
    match extension {
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        other => panic!("the index references an unexpected file type: {other}"),
    }
}
