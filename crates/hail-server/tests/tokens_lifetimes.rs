mod common;
mod tokens_support;

use std::sync::Arc;
use std::time::Instant;

use axum::http::StatusCode;
use common::secrets::{KEK_A, store};
use hail_proto::Secret;
use hail_proto::auth::{AuthorizationCodeGrant, ClientId};
use hail_proto::client::ClientInfo;
use hail_server::store::devices;
use hail_server::tokens::keys::SECRET_TIMEOUT;
use hail_server::tokens::{Clock, GrantError, ManualClock, ROTATED_TOKEN_MARGIN, SESSION_LIFETIME};
use time::Duration;
use tokens_support::{
    DESKTOP_CLIENT, FlakyStore, HangingStore, Harness, assert_invalid_grant, assert_invalid_token,
    code_form, count, form_request, issued, limits, refresh_form, router, send, service_with,
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn each_refresh_slides_the_session_until_the_absolute_limit() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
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
        .advance(SESSION_LIFETIME - elapsed - Duration::minutes(1));
    let last = harness.refresh(&current.refresh).await;
    assert_eq!(last.status, StatusCode::OK, "{}", last.text);
    current = issued(&last);
    harness
        .clock
        .advance(Duration::minutes(1) + Duration::seconds(1));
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

fn device_of(issued: &tokens_support::Issued) -> Uuid {
    Uuid::parse_str(issued.device_id.as_deref().unwrap()).unwrap()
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

    let signed_in = harness.sign_in(ada, None).await;
    let other_device = new_device(&harness, ada, "hail-desktop").await;
    sqlx::query("update session set device_id = $1 where device_id = $2 and revoked_at is null")
        .bind(other_device)
        .bind(device_of(&signed_in))
        .execute(&harness.pool)
        .await
        .unwrap();
    assert_invalid_token(&harness.device(&signed_in.access).await);

    let (code, verifier) = harness.code(ada, "hail-console", None, None).await;
    let console = harness
        .post(
            "/oauth/token",
            &code_form("hail-console", &code, &verifier, None),
            None,
        )
        .await;
    let console = issued(&console);
    assert_eq!(
        harness.device(&console.access).await.status,
        StatusCode::NOT_FOUND
    );
    sqlx::query(
        "update session set user_id = $1 where client_id = 'hail-console' and revoked_at is null",
    )
    .bind(bob)
    .execute(&harness.pool)
    .await
    .unwrap();
    assert_invalid_token(&harness.device(&console.access).await);

    let signed_in = harness.sign_in(ada, None).await;
    assert_eq!(
        harness.device(&signed_in.access).await.status,
        StatusCode::OK
    );
    sqlx::query(
        "with moved as (update device set client_id = 'hail-cli' where id = $1 returning id) \
         update session set client_id = 'hail-cli' \
         where device_id = (select id from moved) and revoked_at is null",
    )
    .bind(device_of(&signed_in))
    .execute(&harness.pool)
    .await
    .unwrap();
    assert_invalid_token(&harness.device(&signed_in.access).await);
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
async fn cleanup_keeps_rows_inside_the_margin_and_removes_older_ones() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    let second = issued(&harness.refresh(&signed_in.refresh).await);
    issued(&harness.refresh(&second.refresh).await);
    harness.code(ada, "hail-desktop", None, None).await;

    let now = harness.clock.now();
    let window = harness.tokens.settings().refresh_ttl + ROTATED_TOKEN_MARGIN;
    for (generation, rotated_at) in [
        (0, now - window - Duration::hours(1)),
        (1, now - window + Duration::hours(1)),
    ] {
        sqlx::query("update refresh_token set rotated_at = $1 where generation = $2")
            .bind(rotated_at)
            .bind(generation)
            .execute(&harness.pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "update authorization_code set created_at = $1 - interval '1 minute', expires_at = $1 \
         where id = (select id from authorization_code where consumed_at is null limit 1)",
    )
    .bind(now - Duration::hours(2))
    .execute(&harness.pool)
    .await
    .unwrap();

    let cleanup = harness.tokens.clean_up().await.unwrap();
    assert!(cleanup.ran);
    assert_eq!((cleanup.refresh_tokens, cleanup.codes), (1, 1));
    let rotated = count(
        &harness.pool,
        "select count(*) from refresh_token where status = 'rotated'",
    )
    .await;
    let current = count(
        &harness.pool,
        "select count(*) from refresh_token where status = 'current'",
    )
    .await;
    assert_eq!((rotated, current), (1, 1));
    assert_eq!(
        count(&harness.pool, "select count(*) from authorization_code").await,
        1
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_hanging_secret_store_blocks_neither_start_up_forever_nor_verification() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    let stuck = service_with(
        &harness.pool,
        Arc::new(ManualClock::starting_now()),
        Arc::new(HangingStore),
    );
    let (code, verifier) = harness.code(ada, "hail-desktop", None, None).await;
    let grant = AuthorizationCodeGrant {
        client_id: ClientId::Desktop,
        code,
        code_verifier: Secret::new(verifier),
        redirect_uri: None,
    };
    let info = ClientInfo::parse(DESKTOP_CLIENT).unwrap();
    let issuing = {
        let stuck = stuck.clone();
        tokio::spawn(async move { stuck.exchange_code(&grant, Some(&info)).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let started = Instant::now();
    stuck.verify_access_token(&signed_in.access).await.unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert!(matches!(
        issuing.await.unwrap(),
        Err(GrantError::Failed(error)) if error.is_unavailable()
    ));

    let started = Instant::now();
    let error = stuck.prepare().await.unwrap_err();
    assert!(started.elapsed() < SECRET_TIMEOUT + std::time::Duration::from_secs(3));
    assert!(error.is_unavailable(), "{error}");
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn issuing_recovers_within_two_seconds_after_the_secret_store_returns() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    harness.sign_in(ada, None).await;
    let flaky = Arc::new(FlakyStore::new(store(&harness.pool, KEK_A, &[])));
    flaky.set_down(true);
    let service = service_with(
        &harness.pool,
        Arc::new(ManualClock::starting_now()),
        flaky.clone(),
    );
    let (code, verifier) = harness.code(ada, "hail-desktop", None, None).await;
    let grant = AuthorizationCodeGrant {
        client_id: ClientId::Desktop,
        code,
        code_verifier: Secret::new(verifier),
        redirect_uri: None,
    };
    let info = ClientInfo::parse(DESKTOP_CLIENT).unwrap();
    assert!(service.exchange_code(&grant, Some(&info)).await.is_err());
    flaky.set_down(false);
    let started = Instant::now();
    loop {
        match service.exchange_code(&grant, Some(&info)).await {
            Ok(_) => break,
            Err(error) => assert!(
                started.elapsed() < std::time::Duration::from_secs(2),
                "issuing has not recovered: {error}"
            ),
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_secret_store_timeout_answers_503_with_retry_after() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    harness.sign_in(ada, None).await;
    let stuck = service_with(
        &harness.pool,
        Arc::new(ManualClock::starting_now()),
        Arc::new(HangingStore),
    );
    let stuck_router = router(harness.pool.clone(), stuck, limits(10_000, 100_000));
    let (code, verifier) = harness.code(ada, "hail-desktop", None, None).await;
    let form = code_form("hail-desktop", &code, &verifier, None);
    for _ in 0..2 {
        let reply = send(
            &stuck_router,
            form_request("/oauth/token", &form, Some(DESKTOP_CLIENT)),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{}",
            reply.text
        );
        assert_eq!(reply.body["error"], "temporarily_unavailable");
        assert!(reply.headers.contains_key(axum::http::header::RETRY_AFTER));
    }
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
