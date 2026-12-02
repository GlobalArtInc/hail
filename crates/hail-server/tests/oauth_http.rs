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
use hail_server::config::{IpNetwork, TrustedProxies};
use hail_server::http::{self, PeerAddr};
use hail_server::oauth::OAuthLimits;
use hail_server::tokens::{ManualClock, TokenService};
use tokens_support::{
    DESKTOP_CLIENT, Reply, app_state, assert_not_cached, form_request, lazy_pool, limits, router,
    secret_store, send, serve_router, service_with,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn service() -> TokenService {
    let pool = lazy_pool();
    service_with(
        &pool,
        Arc::new(ManualClock::starting_now()),
        secret_store(&pool),
    )
}

fn router_with(limits: OAuthLimits) -> Router {
    router(lazy_pool(), service(), limits)
}

fn router_with_limit(limit: u32) -> Router {
    router_with(limits(limit, 10_000))
}

async fn token_via(
    router: &Router,
    form: &str,
    client: Option<&str>,
    peer: &str,
    forwarded: Option<&str>,
) -> Reply {
    let mut request = form_request("/oauth/token", form, client);
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(PeerAddr(peer));
    if let Some(forwarded) = forwarded {
        request
            .headers_mut()
            .insert("x-forwarded-for", forwarded.parse().unwrap());
    }
    send(router, request).await
}

async fn token(router: &Router, form: &str, client: Option<&str>, peer: &str) -> Reply {
    token_via(router, form, client, peer, None).await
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
    assert_eq!(unknown_client.status, StatusCode::BAD_REQUEST);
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
            .raw()
            .contains(r#"hail_token_rejections_total{endpoint="token",reason="grant_type"} 1"#),
        "{}",
        metrics.raw()
    );
    assert!(metrics.raw().contains("hail_http_requests_total"));
}

const FAILING: &str = "grant_type=password&client_id=hail-desktop";

#[tokio::test]
async fn failed_attempts_are_limited_per_address_and_forwarded_for_is_not_trusted_by_default() {
    let router = router_with(limits(3, 10_000));
    for spoof in ["203.0.113.1", "203.0.113.2", "203.0.113.3"] {
        let reply = token_via(&router, FAILING, None, "192.0.2.7:1000", Some(spoof)).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    let limited = token_via(
        &router,
        FAILING,
        None,
        "192.0.2.7:1001",
        Some("203.0.113.4"),
    )
    .await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(limited.body["error"], "temporarily_unavailable");
    let retry_after: u64 = limited.headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&retry_after));
    assert_not_cached(&limited);
    let other = token(&router, FAILING, None, "192.0.2.8:1000").await;
    assert_eq!(other.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_trusted_proxy_passes_the_rightmost_untrusted_forwarded_address() {
    let router = router_with(OAuthLimits {
        trusted_proxies: TrustedProxies::new(vec!["192.0.2.10".parse::<IpNetwork>().unwrap()]),
        ..limits(2, 10_000)
    });
    for _ in 0..2 {
        let reply = token_via(&router, FAILING, None, "192.0.2.10:1", Some("198.51.100.1")).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    let limited = token_via(&router, FAILING, None, "192.0.2.10:2", Some("198.51.100.1")).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    let spoofed_left = token_via(
        &router,
        FAILING,
        None,
        "192.0.2.10:3",
        Some("198.51.100.1, 198.51.100.2"),
    )
    .await;
    assert_eq!(spoofed_left.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn every_request_counts_against_the_wide_per_address_limit() {
    let router = router_with(limits(10_000, 3));
    let revoke = "client_id=hail-desktop&token=abc";
    for _ in 0..2 {
        assert_eq!(
            token(&router, FAILING, None, "192.0.2.9:1").await.status,
            StatusCode::BAD_REQUEST
        );
    }
    let mut request = form_request("/oauth/revoke", revoke, Some(DESKTOP_CLIENT));
    request
        .extensions_mut()
        .insert(PeerAddr("192.0.2.9:2".parse().unwrap()));
    assert_eq!(send(&router, request).await.status, StatusCode::OK);
    let limited = token(&router, FAILING, None, "192.0.2.9:3").await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn a_body_that_stops_arriving_is_answered_with_408() {
    let (address, mut servers) = serve_router(router_with_limit(100)).await;
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            b"POST /oauth/token HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: 100\r\n\r\ngrant_type=",
        )
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let mut response = vec![0; 1024];
    let read = tokio::time::timeout(Duration::from_secs(20), stream.read(&mut response))
        .await
        .expect("the server kept waiting for the body")
        .unwrap();
    let text = String::from_utf8_lossy(&response[..read]).to_string();
    assert!(text.starts_with("HTTP/1.1 408"), "{text}");
    assert!(text.contains("invalid_request"), "{text}");
    assert!(started.elapsed() >= http::BODY_TIMEOUT - Duration::from_secs(1));
    servers.shut_down(Duration::from_secs(1)).await;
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
    assert_eq!(missing.headers[header::CACHE_CONTROL], "no-store");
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
        reply.raw().contains("hail_signing_key_rotations_total 0"),
        "{}",
        reply.raw()
    );
    assert!(reply.raw().contains("hail_db_pool_connections"));
}

#[tokio::test]
async fn an_address_blocked_for_failures_is_refused_before_its_body_is_read() {
    let router = router_with(limits(1, 10_000));
    let garbage = token(&router, "not a form", None, "127.0.0.1:9").await;
    assert_eq!(garbage.status, StatusCode::BAD_REQUEST);
    let (address, mut servers) = serve_router(router).await;
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            b"POST /oauth/token HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: 100\r\n\r\ngrant_type=",
        )
        .await
        .unwrap();
    let mut response = vec![0; 1024];
    let read = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut response))
        .await
        .expect("the blocked client was kept waiting for its body")
        .unwrap();
    let text = String::from_utf8_lossy(&response[..read]).to_string();
    assert!(text.starts_with("HTTP/1.1 429"), "{text}");
    servers.shut_down(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn body_reads_beyond_the_concurrency_limit_get_503() {
    let router = router_with(OAuthLimits {
        concurrent_bodies: 1,
        ..limits(10_000, 10_000)
    });
    let (address, mut servers) = serve_router(router.clone()).await;
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            b"POST /oauth/token HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: 100\r\n\r\ngrant_type=",
        )
        .await
        .unwrap();
    let started = std::time::Instant::now();
    loop {
        let reply = token(&router, FAILING, None, "192.0.2.50:1").await;
        if reply.status == StatusCode::SERVICE_UNAVAILABLE {
            assert_eq!(reply.body["error"], "temporarily_unavailable");
            assert!(reply.headers.contains_key(header::RETRY_AFTER));
            break;
        }
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the slow body did not hold its slot"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(stream);
    servers.shut_down(Duration::from_secs(1)).await;
}

#[test]
fn reply_messages_never_show_token_values() {
    let raw = r#"{"access_token":"live-access-value","refresh_token":"live-refresh-value","token_type":"Bearer","push":{"handle":"live-handle-value"}}"#;
    let reply = Reply::new(StatusCode::OK, axum::http::HeaderMap::new(), raw.to_owned());
    for shown in [reply.summary(), format!("{reply:?}")] {
        assert!(shown.contains("status 200"), "{shown}");
        assert!(shown.contains("<redacted, 17 chars>"), "{shown}");
        assert!(shown.contains("Bearer"), "{shown}");
        for value in [
            "live-access-value",
            "live-refresh-value",
            "live-handle-value",
        ] {
            assert!(
                !shown.contains(value),
                "a token value reached a test message"
            );
        }
    }
    let plain = Reply::new(
        StatusCode::OK,
        axum::http::HeaderMap::new(),
        "not json live-access-value".to_owned(),
    );
    assert!(!plain.summary().contains("live-access-value"));
}
