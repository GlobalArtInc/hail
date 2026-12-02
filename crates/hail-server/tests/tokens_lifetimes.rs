mod common;
mod tokens_support;

use std::sync::Arc;
use std::time::Instant;

use axum::http::StatusCode;
use hail_server::store::devices;
use hail_server::tokens::keys::SECRET_TIMEOUT;
use hail_server::tokens::{ManualClock, SESSION_LIFETIME};
use time::Duration;
use tokens_support::{
    DESKTOP_CLIENT, HangingStore, Harness, assert_invalid_grant, assert_invalid_token, count,
    form_request, issued, limits, refresh_form, router, send, service_with,
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn each_refresh_slides_the_session_until_the_absolute_limit() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let mut current = harness.sign_in(ada, None).await;
    let mut elapsed = Duration::ZERO;
    for step in [20, 20, 29, 29, 29, 29, 18] {
        harness.clock.advance(Duration::days(step));
        elapsed += Duration::days(step);
        let reply = harness.refresh(&current.refresh).await;
        assert_eq!(
            reply.status,
            StatusCode::OK,
            "day {}: {}",
            elapsed.whole_days(),
            reply.text
        );
        current = issued(&reply);
    }
    assert_eq!(elapsed, Duration::days(174));
    harness
        .clock
        .advance(SESSION_LIFETIME - elapsed + Duration::seconds(1));
    assert_invalid_grant(&harness.refresh(&current.refresh).await);
    assert_invalid_token(&harness.device(&current.access).await);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_session_without_refresh_ends_after_the_refresh_lifetime() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    harness
        .clock
        .advance(harness.tokens.settings().refresh_ttl + Duration::seconds(1));
    assert_invalid_grant(&harness.refresh(&signed_in.refresh).await);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_disabled_user_cannot_refresh_and_the_token_is_not_rotated() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    sqlx::query("update app_user set status = 'disabled' where id = $1")
        .bind(ada)
        .execute(&harness.pool)
        .await
        .unwrap();
    assert_invalid_grant(&harness.refresh(&signed_in.refresh).await);
    let rotated = count(
        &harness.pool,
        "select count(*) from refresh_token where status = 'rotated'",
    )
    .await;
    assert_eq!(rotated, 0);
    harness.finish().await;
}

async fn new_device(harness: &Harness, user_id: Uuid, client: &str) -> Uuid {
    devices::create(
        &harness.pool,
        &harness.scope,
        &devices::NewDevice {
            user_id,
            client_id: client.to_owned(),
            platform: "macos".to_owned(),
            app_version: "1.0.0".to_owned(),
            core_version: "1.0.0".to_owned(),
            model: None,
            os_version: None,
        },
    )
    .await
    .unwrap()
    .id
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_access_token_must_match_the_user_device_and_client_of_its_session() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let bob = harness.user("bob@own.test").await;
    let moves = [
        (
            ada,
            new_device(&harness, ada, "hail-desktop").await,
            "hail-desktop",
        ),
        (
            bob,
            new_device(&harness, bob, "hail-desktop").await,
            "hail-desktop",
        ),
        (ada, new_device(&harness, ada, "hail-cli").await, "hail-cli"),
    ];
    for (user_id, device_id, client_id) in moves {
        let signed_in = harness.sign_in(ada, None).await;
        assert_eq!(
            harness.device(&signed_in.access).await.status,
            StatusCode::OK
        );
        sqlx::query(
            "update session set user_id = $1, device_id = $2, client_id = $3 \
             where device_id = $4 and revoked_at is null",
        )
        .bind(user_id)
        .bind(device_id)
        .bind(client_id)
        .bind(Uuid::parse_str(signed_in.device_id.as_deref().unwrap()).unwrap())
        .execute(&harness.pool)
        .await
        .unwrap();
        assert_invalid_token(&harness.device(&signed_in.access).await);
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_database_refuses_a_second_active_signing_key() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    harness.sign_in(ada, None).await;
    let error = sqlx::query(
        "insert into signing_key (org_id, kid, public_key, secret_ref, retire_after) \
         values ($1, repeat('S', 43), decode(repeat('0d', 32), 'hex'), 'second', now())",
    )
    .bind(harness.scope.org_id())
    .execute(&harness.pool)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23505")
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn cleanup_removes_old_rotated_tokens_and_codes_but_keeps_current_ones() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    issued(&harness.refresh(&signed_in.refresh).await);
    harness.code(ada, "hail-desktop", None, None).await;

    let early = harness.tokens.clean_up().await.unwrap();
    assert!(early.ran);
    assert_eq!((early.refresh_tokens, early.codes), (0, 0));

    harness
        .clock
        .advance(harness.tokens.settings().refresh_ttl + Duration::days(1) + Duration::minutes(1));
    let late = harness.tokens.clean_up().await.unwrap();
    assert_eq!((late.refresh_tokens, late.codes), (1, 2));
    let left = count(
        &harness.pool,
        "select count(*) from refresh_token where status = 'current'",
    )
    .await;
    assert_eq!(left, 1);
    assert_eq!(
        count(&harness.pool, "select count(*) from authorization_code").await,
        0
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_hanging_secret_store_fails_within_its_timeout() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    let stuck = service_with(
        &harness.pool,
        Arc::new(ManualClock::starting_now()),
        Arc::new(HangingStore),
    );
    let started = Instant::now();
    let error = stuck.prepare().await.unwrap_err().to_string();
    assert!(started.elapsed() < SECRET_TIMEOUT + std::time::Duration::from_secs(3));
    assert!(error.contains("cannot be used"), "{error}");
    stuck.verify_access_token(&signed_in.access).await.unwrap();
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_cancelled_rotation_leaves_no_private_key_without_a_signing_key() {
    let harness = Harness::new(8).await;
    let ada = harness.user("ada@own.test").await;
    harness.sign_in(ada, None).await;
    for wait in 0..12 {
        let rotation = harness.tokens.rotate_signing_key();
        let _ = tokio::time::timeout(std::time::Duration::from_millis(wait), rotation).await;
    }
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let secrets = count(
            &harness.pool,
            "select count(*) from secret where purpose = 'signing_key'",
        )
        .await;
        let keys = count(&harness.pool, "select count(*) from signing_key").await;
        if secrets == keys {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{secrets} secrets for {keys} keys"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn successes_do_not_use_the_failure_limit_and_failures_stay_with_their_address() {
    let harness = Harness::new(4).await;
    let limited = router(
        harness.pool.clone(),
        harness.tokens.clone(),
        limits(3, 10_000),
    );
    let ada = harness.user("ada@own.test").await;
    let from = |form: String, peer: &str| {
        let mut request = form_request("/oauth/token", &form, Some(DESKTOP_CLIENT));
        request
            .extensions_mut()
            .insert(hail_server::http::PeerAddr(peer.parse().unwrap()));
        request
    };
    for _ in 0..12 {
        let signed_in = harness.sign_in(ada, None).await;
        let reply = send(
            &limited,
            from(
                refresh_form("hail-desktop", &signed_in.refresh),
                "192.0.2.1:1",
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    }
    for _ in 0..3 {
        let reply = send(
            &limited,
            from(refresh_form("hail-desktop", &"x".repeat(43)), "192.0.2.1:2"),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    let signed_in = harness.sign_in(ada, None).await;
    let blocked = send(
        &limited,
        from(
            refresh_form("hail-desktop", &signed_in.refresh),
            "192.0.2.1:3",
        ),
    )
    .await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    let elsewhere = send(
        &limited,
        from(
            refresh_form("hail-desktop", &signed_in.refresh),
            "192.0.2.2:1",
        ),
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::OK, "{}", elsewhere.text);
    harness.finish().await;
}
