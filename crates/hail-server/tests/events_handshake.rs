mod common;
mod events_support;
mod tokens_support;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use hail_server::events::{EventSettings, Limits};

use events_support::{Replica, close_code, connect, refused_with, send_text, wait_for_open};
use tokens_support::{DESKTOP_CLIENT, Harness, ISSUER, send};

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn connections_are_limited_per_session_and_per_user() {
    let h = Harness::new(4).await;
    let settings = EventSettings {
        limits: Limits {
            per_session: 2,
            per_user: 3,
            total: 100,
        },
        ..EventSettings::default()
    };
    let r = Replica::start(&h, settings).await;
    let ada = h.user("ada@example.test").await;
    let first = h.sign_in(ada, None).await;
    let second = h.sign_in(ada, None).await;
    let mut open = vec![
        r.connect(&first.access, "").await,
        r.connect(&first.access, "").await,
    ];
    refused_with(
        connect(r.address, &first.access, "", &[], None).await,
        429,
        "too_many_connections",
    );
    open.push(r.connect(&second.access, "").await);
    refused_with(
        connect(r.address, &second.access, "", &[], None).await,
        429,
        "too_many_connections",
    );
    assert_eq!(r.events.open_connections(), 3);
    drop(open);
    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_handshake_takes_the_token_from_the_header_only_and_checks_the_origin() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let in_query = format!("?access_token={}", signed.access);
    refused_with(
        connect(r.address, "", &in_query, &[], None).await,
        401,
        "unauthorized",
    );
    refused_with(
        connect(r.address, &signed.access, &in_query, &[], None).await,
        400,
        "invalid_request",
    );
    refused_with(
        connect(r.address, "not-a-token", "", &[], None).await,
        401,
        "invalid_token",
    );
    refused_with(
        connect(
            r.address,
            &signed.access,
            "?last_event_id=1&last_event_id=2",
            &[],
            None,
        )
        .await,
        400,
        "invalid_request",
    );
    let foreign = [("origin", "https://evil.example")];
    refused_with(
        connect(r.address, &signed.access, "", &foreign, None).await,
        403,
        "forbidden_origin",
    );
    let own = [("origin", ISSUER)];
    assert!(
        connect(r.address, &signed.access, "", &own, None)
            .await
            .is_ok()
    );

    let plain = Request::get("/api/v1/events")
        .header(header::AUTHORIZATION, format!("Bearer {}", signed.access))
        .header("hail-client", DESKTOP_CLIENT)
        .body(Body::empty())
        .unwrap();
    let reply = send(&r.router, plain).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["code"], "websocket_required");
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");

    let not_upgradable = Request::get("/api/v1/events")
        .header(header::AUTHORIZATION, format!("Bearer {}", signed.access))
        .header("hail-client", DESKTOP_CLIENT)
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_VERSION, "13")
        .header(header::SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
        .body(Body::empty())
        .unwrap();
    let reply = send(&r.router, not_upgradable).await;
    assert_eq!(reply.status, StatusCode::UPGRADE_REQUIRED);
    assert_eq!(reply.body["code"], "websocket_required");
    assert_eq!(reply.headers[header::UPGRADE], "websocket");

    r.stop().await;
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn client_messages_are_refused_and_shutdown_closes_every_stream() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;

    let mut talker = r.connect(&signed.access, "").await;
    send_text(&mut talker, "hello".to_owned()).await;
    assert_eq!(close_code(&mut talker).await, Some(1003));
    drop(talker);
    wait_for_open(&r.events, 0).await;
    let mut flooder = r.connect(&signed.access, "").await;
    send_text(&mut flooder, "x".repeat(5000)).await;
    assert_eq!(close_code(&mut flooder).await, Some(1009));
    drop(flooder);
    wait_for_open(&r.events, 0).await;

    let mut open = r.connect(&signed.access, "").await;
    assert!(r.events.shut_down(Duration::from_secs(5)).await);
    assert_eq!(close_code(&mut open).await, Some(1001));
    refused_with(
        connect(r.address, &signed.access, "", &[], None).await,
        503,
        "unavailable",
    );

    r.stop().await;
    h.finish().await;
}
