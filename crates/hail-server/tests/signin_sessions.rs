mod common;
mod signin_support;
mod tokens_support;

use axum::http::StatusCode;
use hail_server::store::users;
use signin_support::{
    PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of, next_form,
};
use time::Duration;
use tokens_support::{DESKTOP_CLIENT, assert_invalid_grant, assert_invalid_token};

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_fifth_failed_input_ends_the_session() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    for _ in 0..4 {
        let reply = harness
            .credentials(&started.session, "ada@example.com", "wrong guess")
            .await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
    }
    let fifth = harness
        .credentials(&started.session, "ada@example.com", "wrong guess")
        .await;
    assert_oauth_error(&fifth, 400, "invalid_session");
    let after = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&after, 400, "invalid_session");
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sessions_expire_ten_minutes_after_the_last_request() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    harness.clock.advance(Duration::minutes(9));
    let kept = harness
        .credentials(&started.session, "ada@example.com", "wrong guess")
        .await;
    assert_step(&kept, "credentials", Some("invalid_credentials"));
    harness.clock.advance(Duration::minutes(9));
    let still = harness
        .credentials(&started.session, "ada@example.com", "wrong guess")
        .await;
    assert_step(&still, "credentials", Some("invalid_credentials"));
    harness.clock.advance(Duration::minutes(10));
    let expired = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&expired, 400, "invalid_session");
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn concurrent_answers_to_one_session_issue_one_code_and_spend_nothing() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    let form = next_form(
        "hail-desktop",
        &started.session,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    );
    let replies = concurrently(&harness, &form, 20).await;
    let codes = replies
        .iter()
        .filter(|reply| reply.body["status"] == "code")
        .count();
    assert_eq!(codes, 1);
    for reply in replies
        .iter()
        .filter(|reply| reply.body["status"] != "code")
    {
        if reply.status == StatusCode::OK {
            assert_step(reply, "credentials", None);
        } else {
            assert_oauth_error(reply, 400, "invalid_session");
        }
    }
    assert_eq!(
        harness
            .count("select count(*) from authorization_code")
            .await,
        1
    );
    assert_eq!(
        harness
            .count("select failed_inputs::bigint from signin_session")
            .await,
        0
    );
    assert_eq!(
        harness.count("select count(*) from signin_failure").await,
        0
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sessions_end_thirty_minutes_after_they_start() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    for _ in 0..3 {
        harness.clock.advance(Duration::minutes(9));
        let kept = harness
            .credentials(&started.session, "ada@example.com", "wrong guess")
            .await;
        assert_step(&kept, "credentials", Some("invalid_credentials"));
    }
    let expires: time::OffsetDateTime = sqlx::query_scalar("select expires_at from signin_session")
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    let created: time::OffsetDateTime = sqlx::query_scalar("select created_at from signin_session")
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(expires - created, Duration::minutes(30));
    harness.clock.advance(Duration::minutes(3));
    let ended = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&ended, 400, "invalid_session");
    harness.finish().await;
}

async fn concurrently(
    harness: &SigninHarness,
    form: &str,
    count: usize,
) -> Vec<tokens_support::Reply> {
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..count {
        let router = harness.router.clone();
        let form = form.to_owned();
        tasks.spawn(async move {
            tokens_support::send(
                &router,
                tokens_support::form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT)),
            )
            .await
        });
    }
    let mut replies = Vec::new();
    while let Some(reply) = tasks.join_next().await {
        replies.push(reply.unwrap());
    }
    replies
}

async fn change(
    harness: &SigninHarness,
    session: &str,
    new: &str,
    confirm: &str,
) -> tokens_support::Reply {
    harness
        .submit(
            session,
            &[("new_password", new), ("confirm_password", confirm)],
        )
        .await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_forced_change_comes_before_any_code_and_signs_out_everywhere() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    let before = harness.sign_in("ada@example.com", PASSWORD).await;
    users::set_must_change_password(&harness.pool, &harness.scope, ada, true)
        .await
        .unwrap();

    let started = harness.start().await;
    let reply = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_step(&reply, "change_password", None);
    assert_eq!(reply.body["fields"][0]["name"], "new_password");
    assert_eq!(reply.body["fields"][1]["name"], "confirm_password");
    assert_eq!(
        harness
            .count("select count(*) from authorization_code where consumed_at is null")
            .await,
        0
    );

    let session = started.session.as_str();
    let short = change(&harness, session, "too short", "too short").await;
    assert_step(&short, "change_password", Some("password_policy"));
    assert!(
        short.body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("12")
    );
    assert!(!short.raw().contains("too short"));
    let mismatch = change(
        &harness,
        session,
        "a much better secret",
        "a much better secreT",
    )
    .await;
    assert_step(&mismatch, "change_password", Some("password_mismatch"));
    let reused = change(&harness, session, PASSWORD, PASSWORD).await;
    assert_step(&reused, "change_password", Some("password_policy"));

    let changed = change(
        &harness,
        session,
        "a much better secret",
        "a much better secret",
    )
    .await;
    let exchanged = harness
        .exchange(&code_of(&changed), &started.verifier)
        .await;
    assert_eq!(exchanged.status, StatusCode::OK, "{}", exchanged.summary());
    let after = tokens_support::issued(&exchanged);
    assert_eq!(harness.device(&after.access).await.status, StatusCode::OK);
    assert_invalid_token(&harness.device(&before.access).await);
    assert_invalid_grant(&harness.refresh(&before.refresh).await);

    let old = harness.attempt("ada@example.com", PASSWORD).await;
    assert_step(&old, "credentials", Some("invalid_credentials"));
    harness
        .sign_in("ada@example.com", "a much better secret")
        .await;
    let changed_events = harness.audit("password_changed").await;
    assert_eq!(changed_events.len(), 1);
    assert_eq!(changed_events[0]["revoked_sessions"], 1);
    let audit = harness.audit_text().await;
    assert!(!audit.contains("a much better secret") && !audit.contains("$argon2"));
    harness.finish().await;
}
