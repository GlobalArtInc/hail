mod common;
mod signin_support;
mod tokens_support;

use axum::http::StatusCode;
use hail_server::store::auth_methods::{self, DEFAULT_METHOD_ID};
use hail_server::store::policies::{self, PolicyScope};
use serde_json::{Value, json};
use signin_support::{SigninHarness, assert_step, code_of};
use time::Duration;
use tokens_support::{Harness, assert_invalid_grant, issued};
use uuid::Uuid;

const PASSWORD: &str = "correct horse battery staple";

async fn user_policy(h: &Harness, user: Uuid, settings: Value) {
    policies::upsert(&h.pool, &h.scope, PolicyScope::User(user), &settings, &[])
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_session_lifetime_policy_ends_new_refresh_families() {
    let h = Harness::new(4).await;
    let ana = h.user("ana@own.test").await;
    let bob = h.user("bob@own.test").await;
    user_policy(&h, ana, json!({"session_lifetime_days": 1})).await;

    let limited = h.sign_in(ana, None).await;
    let free = h.sign_in(bob, None).await;
    user_policy(&h, bob, json!({"session_lifetime_days": 1})).await;

    h.clock.advance(Duration::hours(20));
    let renewed = h.refresh(&limited.refresh).await;
    assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.summary());
    let limited = issued(&renewed);
    let renewed = h.refresh(&free.refresh).await;
    assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.summary());
    let free = issued(&renewed);

    h.clock.advance(Duration::hours(4) + Duration::seconds(1));
    assert_invalid_grant(&h.refresh(&limited.refresh).await);
    let renewed = h.refresh(&free.refresh).await;
    assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.summary());

    let ends: Vec<Option<time::OffsetDateTime>> =
        sqlx::query_scalar("select lifetime_ends_at from session where user_id = $1")
            .bind(ana)
            .fetch_all(&h.pool)
            .await
            .unwrap();
    assert_eq!(ends.len(), 1);
    assert!(ends[0].is_some());
    h.finish().await;
}

async fn forced_change(harness: &SigninHarness, new_password: &str) -> tokens_support::Reply {
    let started = harness.start().await;
    let reply = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_step(&reply, "change_password", None);
    harness
        .submit(
            &started.session,
            &[
                ("new_password", new_password),
                ("confirm_password", new_password),
            ],
        )
        .await
}

async fn set_min_length(harness: &SigninHarness, min_length: u32) {
    let mut method = auth_methods::find(&harness.pool, &harness.scope, DEFAULT_METHOD_ID)
        .await
        .unwrap()
        .unwrap();
    method.config = json!({"min_length": min_length, "lockout_after": 10, "lockout_minutes": 15});
    auth_methods::update(&harness.pool, &harness.scope, &method)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_password_method_minimum_replaces_the_configured_one() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), true).await;

    set_min_length(&harness, 20).await;
    let short = forced_change(&harness, "fifteen chars!!").await;
    assert_step(&short, "change_password", Some("password_policy"));
    assert!(
        short.body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("20")
    );

    set_min_length(&harness, 8).await;
    let accepted = forced_change(&harness, "ten chars!").await;
    code_of(&accepted);
    harness.finish().await;
}
