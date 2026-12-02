mod common;
mod tokens_support;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_server::http::{self, PeerAddr};
use hail_server::oauth::OAuthState;
use hail_server::oauth::rate_limit::RateLimiter;
use hail_server::tokens::{ManualClock, TokenService};
use tokens_support::{
    DESKTOP_CLIENT, Reply, app_state, assert_not_cached, form_request, lazy_pool, send, settings,
};

fn service() -> TokenService {
    TokenService::new(
        lazy_pool(),
        settings(),
        Arc::new(ManualClock::starting_now()),
        Arc::new(common::secrets::store(
            &lazy_pool(),
            common::secrets::KEK_A,
            &[],
        )),
    )
    .unwrap()
}

fn router_with_limit(limit: u32) -> Router {
    let tokens = service();
    http::app_router(
        app_state(lazy_pool()),
        OAuthState::with_limiter(
            tokens,
            RateLimiter::new(limit, Duration::from_secs(60), 100),
        ),
        true,
    )
}

async fn token(router: &Router, form: &str, client: Option<&str>, peer: &str) -> Reply {
    let mut request = form_request("/oauth/token", form, client);
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(PeerAddr(peer));
    send(router, request).await
}

#[tokio::test]
async fn token_errors_are_oauth_json_and_never_cached() {
    let router = router_with_limit(100);
    let peer = "192.0.2.1:4000";
    let unsupported = token(
        &router,
        "grant_type=password&client_id=hail-desktop",
        None,
        peer,
    )
    .await;
    assert_eq!(unsupported.status, StatusCode::BAD_REQUEST);
    assert_eq!(unsupported.body["error"], "unsupported_grant_type");
    assert_eq!(
        unsupported.headers[header::CONTENT_TYPE],
        "application/json"
    );
    assert_not_cached(&unsupported);

    let form = "grant_type=refresh_token&client_id=hail-tv&refresh_token=abc";
    let unknown_client = token(&router, form, None, peer).await;
    assert_eq!(unknown_client.status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown_client.body["error"], "invalid_client");
    assert_not_cached(&unknown_client);

    let form = "grant_type=refresh_token&client_id=hail-desktop&refresh_token=abc";
    let no_header = token(&router, form, None, peer).await;
    assert_eq!(no_header.status, StatusCode::BAD_REQUEST);
    assert_eq!(no_header.body["error"], "invalid_request");

    let malformed = token(&router, form, Some(DESKTOP_CLIENT), peer).await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
    assert_eq!(malformed.body["error"], "invalid_grant");
    assert_not_cached(&malformed);

    let duplicated = token(
        &router,
        "grant_type=refresh_token&grant_type=refresh_token&client_id=hail-desktop",
        None,
        peer,
    )
    .await;
    assert_eq!(duplicated.body["error"], "invalid_request");

    let json = Request::post("/oauth/token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"grant_type":"refresh_token"}"#))
        .unwrap();
    let json = send(&router, json).await;
    assert_eq!(json.status, StatusCode::BAD_REQUEST);
    assert_eq!(json.body["error"], "invalid_request");
    assert_not_cached(&json);

    let revoke = send(
        &router,
        form_request(
            "/oauth/revoke",
            "client_id=hail-desktop&token=abc",
            Some(DESKTOP_CLIENT),
        ),
    )
    .await;
    assert_eq!(revoke.status, StatusCode::OK);
    assert_not_cached(&revoke);

    let metrics = send(
        &router,
        Request::get("/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert!(
        metrics
            .text
            .contains(r#"hail_token_rejections_total{endpoint="token",reason="grant_type"} 1"#),
        "{}",
        metrics.text
    );
    assert!(metrics.text.contains("hail_http_requests_total"));
}

#[tokio::test]
async fn the_token_endpoint_limits_requests_per_address() {
    let router = router_with_limit(3);
    let form = "grant_type=password&client_id=hail-desktop";
    for _ in 0..3 {
        let reply = token(&router, form, None, "192.0.2.7:1000").await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    let limited = token(&router, form, None, "192.0.2.7:1001").await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(limited.body["error"], "temporarily_unavailable");
    let retry_after: u64 = limited.headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&retry_after));
    assert_not_cached(&limited);
    let other = token(&router, form, None, "192.0.2.8:1000").await;
    assert_eq!(other.status, StatusCode::BAD_REQUEST);
}

fn bearer(router: &Router, token: Option<&str>) -> impl Future<Output = Reply> {
    let mut builder = Request::get("/api/v1/me/device").header("Hail-Client", DESKTOP_CLIENT);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    send(router, builder.body(Body::empty()).unwrap())
}

#[tokio::test]
async fn the_api_answers_401_with_a_bearer_challenge() {
    let router = router_with_limit(100);
    let missing = bearer(&router, None).await;
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED);
    assert_eq!(missing.headers[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(
        missing.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert_eq!(missing.body["status"], 401);

    let forged = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"at+jwt"}"#);
    let payload = URL_SAFE_NO_PAD.encode(r#"{"sub":"x"}"#);
    for token in ["garbage", &format!("{forged}.{payload}."), "a.b.c"] {
        let reply = bearer(&router, Some(token)).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{token}");
        assert_eq!(
            reply.headers[header::WWW_AUTHENTICATE],
            r#"Bearer error="invalid_token""#
        );
        assert_eq!(reply.body["code"], "invalid_token");
    }
}

#[tokio::test]
async fn the_separate_metrics_listener_also_reports_token_metrics() {
    let tokens = service();
    let router = http::app_metrics_router(app_state(lazy_pool()), tokens.metrics());
    let reply = send(
        &router,
        Request::get("/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(
        reply.text.contains("hail_signing_key_rotations_total 0"),
        "{}",
        reply.text
    );
    assert!(reply.text.contains("hail_db_pool_connections"));
}
