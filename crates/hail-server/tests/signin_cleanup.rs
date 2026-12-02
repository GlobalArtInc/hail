mod common;
mod signin_support;
mod tokens_support;

use signin_support::{PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of, fail};
use time::Duration;

const HOME: &str = "198.51.100.7:4000";

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn cleanup_removes_finished_and_expired_sessions_and_stale_failures() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    harness.sign_in("ada@example.com", PASSWORD).await;
    let failed = harness.start().await;
    let reply = harness
        .credentials(&failed.session, "ghost@example.com", "wrong guess")
        .await;
    assert_step(&reply, "credentials", Some("invalid_credentials"));
    let live = harness.start().await;
    harness.clock.advance(Duration::minutes(5));
    let fresh = harness.start().await;
    harness.clock.advance(Duration::minutes(6));
    let cleanup = harness.signin.clean_up().await.unwrap();
    assert!(cleanup.ran);
    assert_eq!(cleanup.sessions, 3);
    assert_eq!(cleanup.failures, 0);
    assert_eq!(
        harness.count("select count(*) from signin_session").await,
        1
    );
    code_of(
        &harness
            .credentials(&fresh.session, "ada@example.com", PASSWORD)
            .await,
    );
    let gone = harness
        .credentials(&live.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&gone, 400, "invalid_session");
    harness.clock.advance(Duration::minutes(15));
    let cleanup = harness.signin.clean_up().await.unwrap();
    assert_eq!(cleanup.failures, 2);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn cleanup_skips_failure_rows_another_transaction_holds() {
    let harness = SigninHarness::new().await;
    fail(&harness, "ghost@example.com", 1, HOME).await;
    fail(&harness, "other@example.com", 1, HOME).await;
    harness.clock.advance(Duration::minutes(16));
    let held = harness.network_key("ghost@example.com", Some(HOME)).await;
    let mut holder = harness.pool.begin().await.unwrap();
    sqlx::query("select 1 from signin_failure where username_hash = $1 for update")
        .bind(held.as_slice())
        .execute(&mut *holder)
        .await
        .unwrap();
    let cleanup =
        tokio::time::timeout(std::time::Duration::from_secs(5), harness.signin.clean_up())
            .await
            .expect("the cleanup waited for a row another transaction holds")
            .unwrap();
    assert_eq!(cleanup.failures, 3);
    holder.rollback().await.unwrap();
    assert_eq!(harness.signin.clean_up().await.unwrap().failures, 1);
    harness.finish().await;
}
