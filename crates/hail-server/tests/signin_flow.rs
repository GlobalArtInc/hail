mod common;
mod signin_support;
mod tokens_support;

use std::collections::BTreeSet;

use axum::http::StatusCode;
use hail_server::store::users;
use signin_support::{
    PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of, first_form, next_form,
    without_session,
};
use time::Duration;
use tokens_support::{DESKTOP_CLIENT, assert_invalid_grant, assert_invalid_token, verifier};

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_sign_in_ends_in_a_code_that_buys_tokens() {
    let harness = SigninHarness::new().await;
    harness.user("Ada@Example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    let fields = &started.reply.body["fields"];
    assert_eq!(fields[0]["name"], "username");
    assert_eq!(fields[0]["kind"], "text");
    assert_eq!(fields[1]["name"], "password");
    assert_eq!(fields[1]["kind"], "secret");
    assert_eq!(started.session.len(), 43);

    let reply = harness
        .credentials(&started.session, " ada@EXAMPLE.com ", PASSWORD)
        .await;
    let code = code_of(&reply);
    tokens_support::assert_not_cached(&reply);
    let exchanged = harness.exchange(&code, &started.verifier).await;
    assert_eq!(exchanged.status, StatusCode::OK, "{}", exchanged.summary());
    let issued = tokens_support::issued(&exchanged);
    assert_eq!(harness.device(&issued.access).await.status, StatusCode::OK);

    let again = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&again, 400, "invalid_session");
    assert_eq!(harness.audit("sign_in_succeeded").await.len(), 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unknown_users_and_wrong_passwords_get_byte_identical_answers() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let wrong = harness.attempt("ada@example.com", "not the password").await;
    let unknown = harness
        .attempt("nobody@example.com", "not the password")
        .await;
    assert_step(&wrong, "credentials", Some("invalid_credentials"));
    assert_eq!(wrong.status, unknown.status);
    assert_eq!(
        serde_json::to_vec(&without_session(&wrong.body)).unwrap(),
        serde_json::to_vec(&without_session(&unknown.body)).unwrap()
    );
    assert_eq!(
        wrong
            .raw()
            .replace(wrong.body["auth_session"].as_str().unwrap(), ""),
        unknown
            .raw()
            .replace(unknown.body["auth_session"].as_str().unwrap(), "")
    );
    let reasons: BTreeSet<String> = harness
        .audit("sign_in_failed")
        .await
        .iter()
        .map(|details| details["reason"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(reasons, BTreeSet::from(["wrong_password".to_owned()]));
    harness.finish().await;
}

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
async fn a_session_is_bound_to_its_client_pkce_method_and_device() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let device = uuid::Uuid::now_v7().to_string();
    let inputs = [("username", "ada@example.com"), ("password", PASSWORD)];

    let started = harness.start().await;
    let other_client = next_form("hail-cli", &started.session, &inputs);
    let reply = harness.post(&other_client, Some(DESKTOP_CLIENT)).await;
    assert_oauth_error(&reply, 400, "invalid_request");
    let retried = harness.submit(&started.session, &inputs).await;
    assert_oauth_error(&retried, 400, "invalid_session");

    let started = harness.start().await;
    let headerless = next_form("hail-desktop", &started.session, &inputs);
    let reply = harness.post(&headerless, None).await;
    assert_oauth_error(&reply, 400, "invalid_request");
    let retried = harness.submit(&started.session, &inputs).await;
    assert_oauth_error(&retried, 400, "invalid_session");

    let started = harness.start().await;
    let other_challenge = format!(
        "{}&code_challenge={}&code_challenge_method=S256",
        next_form("hail-desktop", &started.session, &inputs),
        hail_server::tokens::codes::s256_challenge(&verifier())
    );
    let reply = harness.post(&other_challenge, Some(DESKTOP_CLIENT)).await;
    assert_oauth_error(&reply, 400, "invalid_request");

    let started = harness.start().await;
    let other_method =
        next_form("hail-desktop", &started.session, &inputs).replace("method=local", "method=corp");
    let reply = harness.post(&other_method, Some(DESKTOP_CLIENT)).await;
    assert_oauth_error(&reply, 400, "invalid_request");

    let started = harness.start_with("hail-desktop", Some(&device)).await;
    let other_device = format!(
        "{}&device_id={}",
        next_form("hail-desktop", &started.session, &inputs),
        uuid::Uuid::now_v7()
    );
    let reply = harness.post(&other_device, Some(DESKTOP_CLIENT)).await;
    assert_oauth_error(&reply, 400, "invalid_request");

    let started = harness.start_with("hail-desktop", Some(&device)).await;
    let same = format!(
        "{}&code_challenge={}&code_challenge_method=S256&device_id={device}",
        next_form("hail-desktop", &started.session, &inputs),
        hail_server::tokens::codes::s256_challenge(&started.verifier)
    );
    let reply = harness.post(&same, Some(DESKTOP_CLIENT)).await;
    let exchanged = harness.exchange(&code_of(&reply), &started.verifier).await;
    assert_eq!(exchanged.status, StatusCode::OK, "{}", exchanged.summary());
    let wrong_verifier = {
        let started = harness.start().await;
        let reply = harness
            .credentials(&started.session, "ada@example.com", PASSWORD)
            .await;
        harness.exchange(&code_of(&reply), &verifier()).await
    };
    assert_invalid_grant(&wrong_verifier);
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

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disabled_users_are_denied_only_after_the_right_password() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    users::disable(&harness.pool, &harness.scope, ada)
        .await
        .unwrap();
    let started = harness.start().await;
    let wrong = harness
        .credentials(&started.session, "ada@example.com", "wrong guess")
        .await;
    assert_step(&wrong, "credentials", Some("invalid_credentials"));
    let right = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&right, 403, "access_denied");
    let after = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&after, 400, "invalid_session");
    let reasons: Vec<String> = harness
        .audit("sign_in_failed")
        .await
        .iter()
        .map(|details| details["reason"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(reasons, vec!["wrong_password", "disabled"]);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn malformed_first_requests_are_refused_before_a_session_exists() {
    let harness = SigninHarness::new().await;
    let pkce = first_form("hail-desktop", &verifier(), None);
    let cases = [
        (
            pkce.replace("code_challenge_method=S256", "code_challenge_method=plain"),
            Some(DESKTOP_CLIENT),
            400,
            "invalid_request",
        ),
        (
            "client_id=hail-desktop&response_type=code&method=local".to_owned(),
            Some(DESKTOP_CLIENT),
            400,
            "invalid_request",
        ),
        (
            format!(
                "client_id=hail-desktop&response_type=code&method=local&code_challenge={}&code_challenge_method=S256",
                "a".repeat(43)
            ),
            Some(DESKTOP_CLIENT),
            400,
            "invalid_request",
        ),
        (
            pkce.replace("method=local", "method=corp"),
            Some(DESKTOP_CLIENT),
            400,
            "invalid_request",
        ),
        (
            pkce.replace("response_type=code", "response_type=token"),
            Some(DESKTOP_CLIENT),
            400,
            "invalid_request",
        ),
        (
            pkce.replace("client_id=hail-desktop", "client_id=hail-tv"),
            Some(DESKTOP_CLIENT),
            401,
            "invalid_client",
        ),
        (pkce.clone(), None, 400, "invalid_request"),
    ];
    for (form, client, status, error) in cases {
        let reply = harness.post(&form, client).await;
        assert_oauth_error(&reply, status, error);
    }
    assert_eq!(
        harness.count("select count(*) from signin_session").await,
        0
    );
    let unknown = harness
        .post(
            &next_form("hail-desktop", &"A".repeat(43), &[]),
            Some(DESKTOP_CLIENT),
        )
        .await;
    assert_oauth_error(&unknown, 400, "invalid_session");
    harness.finish().await;
}
