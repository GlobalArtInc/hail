mod common;
mod signin_support;
mod tokens_support;

use std::time::{Duration as StdDuration, Instant};

use hail_proto::Secret;
use hail_server::passwords::{self, HashSettings, PasswordHasher};
use hail_server::signin::failure_key;
use hail_server::store::signin_failures;
use signin_support::{
    FAST_HASH, Options, PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of,
    without_session,
};
use time::Duration;

async fn fail(harness: &SigninHarness, username: &str, times: usize) {
    let mut started = harness.start().await;
    let mut used = 0;
    for _ in 0..times {
        if used == 4 {
            started = harness.start().await;
            used = 0;
        }
        let reply = harness
            .credentials(&started.session, username, "wrong guess")
            .await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
        used += 1;
    }
}

fn reasons(events: &[serde_json::Value]) -> Vec<String> {
    events
        .iter()
        .map(|details| details["reason"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn ten_failures_lock_the_name_and_pauses_grow_until_success() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10).await;
    assert_eq!(harness.audit("sign_in_locked").await.len(), 1);

    let jobs = harness.signin.hasher().jobs();
    let locked = harness.attempt("ada@example.com", PASSWORD).await;
    assert_step(&locked, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    assert_eq!(
        reasons(&harness.audit("sign_in_failed").await)
            .last()
            .unwrap(),
        "locked"
    );

    harness.clock.advance(Duration::seconds(61));
    fail(&harness, "ada@example.com", 1).await;
    let key = failure_key(&harness.scope, "ada@example.com");
    let until = signin_failures::locked_until(&harness.pool, &harness.scope, &key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(until - harness.tokens.now(), Duration::minutes(2));
    harness.clock.advance(Duration::seconds(61));
    let still = harness.attempt("ada@example.com", PASSWORD).await;
    assert_step(&still, "credentials", Some("invalid_credentials"));
    harness.clock.advance(Duration::seconds(60));
    harness.sign_in("ada@example.com", PASSWORD).await;
    assert!(
        signin_failures::locked_until(&harness.pool, &harness.scope, &key)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        harness.count("select count(*) from signin_failure").await,
        0
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn names_without_an_account_lock_and_answer_the_same_way() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10).await;
    fail(&harness, "ghost@example.com", 10).await;
    assert_eq!(harness.audit("sign_in_locked").await.len(), 2);
    let jobs = harness.signin.hasher().jobs();
    let existing = harness.attempt("ada@example.com", PASSWORD).await;
    let ghost = harness.attempt("ghost@example.com", PASSWORD).await;
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    assert_eq!(existing.status, ghost.status);
    assert_eq!(
        without_session(&existing.body),
        without_session(&ghost.body)
    );
    let reasons = reasons(&harness.audit("sign_in_failed").await);
    assert_eq!(&reasons[reasons.len() - 2..], ["locked", "locked"]);
    let other = harness.attempt("ghost2@example.com", PASSWORD).await;
    assert_step(&other, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs + 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_address_gets_twenty_failures_a_minute() {
    let harness = SigninHarness::with(Options {
        challenge_failures: 20,
        ..Options::default()
    })
    .await;
    for index in 0..20 {
        let started = harness.start().await;
        let form = signin_support::next_form(
            "hail-desktop",
            &started.session,
            &[("username", &format!("u{index}@example.com"))],
        );
        let reply = harness.post_from(&form, "198.51.100.7:4000").await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
    }
    let started = harness.start().await;
    let form = signin_support::next_form(
        "hail-desktop",
        &started.session,
        &[("username", "u@example.com"), ("password", "x")],
    );
    let limited = harness.post_from(&form, "198.51.100.7:4000").await;
    assert_oauth_error(&limited, 429, "temporarily_unavailable");
    assert!(limited.headers.contains_key("retry-after"));
    let elsewhere = harness.post_from(&form, "198.51.100.8:4000").await;
    assert_step(&elsewhere, "credentials", Some("invalid_credentials"));
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_full_hashing_queue_answers_503_without_counting_a_failure() {
    let harness = SigninHarness::with(Options {
        hash: HashSettings {
            concurrency: 1,
            queue: 0,
            ..FAST_HASH
        },
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    let held = harness.signin.hasher().ticket().unwrap();
    let busy = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&busy, 503, "temporarily_unavailable");
    assert_eq!(busy.headers["retry-after"], "1");
    assert_eq!(
        harness.count("select count(*) from signin_failure").await,
        0
    );
    assert_eq!(
        harness
            .count("select coalesce(sum(failed_inputs), 0)::bigint from signin_session")
            .await,
        0
    );
    drop(held);
    let reply = harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    code_of(&reply);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn outdated_hashes_are_replaced_at_sign_in_and_oversized_passwords_are_not_hashed() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", None, false).await;
    let old = PasswordHasher::new(&HashSettings {
        memory_kib: 128,
        ..FAST_HASH
    })
    .unwrap();
    passwords::set_password(
        &harness.pool,
        &harness.scope,
        &old,
        ada,
        &Secret::new(PASSWORD),
        false,
    )
    .await
    .unwrap();
    assert!(harness.stored_hash(ada).await.contains("$m=128,"));
    harness.sign_in("ada@example.com", PASSWORD).await;
    let rehashed = harness.stored_hash(ada).await;
    assert!(rehashed.contains("$m=256,"), "{rehashed}");
    assert!(
        passwords::verify(
            &harness.pool,
            &harness.scope,
            harness.signin.hasher(),
            ada,
            &Secret::new(PASSWORD)
        )
        .await
        .unwrap()
    );

    let jobs = harness.signin.hasher().jobs();
    let long = "a".repeat(1025);
    let refused = harness.attempt("ada@example.com", &long).await;
    assert_step(&refused, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    let boundary = harness.attempt("ada@example.com", &"a".repeat(1024)).await;
    assert_step(&boundary, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs + 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn cleanup_removes_finished_and_expired_sessions_and_stale_failures() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    harness.sign_in("ada@example.com", PASSWORD).await;
    fail(&harness, "ghost@example.com", 1).await;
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
    let reply = harness
        .credentials(&fresh.session, "ada@example.com", PASSWORD)
        .await;
    code_of(&reply);
    let gone = harness
        .credentials(&live.session, "ada@example.com", PASSWORD)
        .await;
    assert_oauth_error(&gone, 400, "invalid_session");
    harness.clock.advance(Duration::minutes(15));
    let cleanup = harness.signin.clean_up().await.unwrap();
    assert_eq!(cleanup.failures, 1);
    harness.finish().await;
}

fn median(mut samples: Vec<StdDuration>) -> StdDuration {
    samples.sort();
    samples[samples.len() / 2]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unknown_users_take_as_long_as_wrong_passwords() {
    let harness = SigninHarness::with(Options {
        hash: HashSettings {
            memory_kib: 8 * 1024,
            iterations: 2,
            ..FAST_HASH
        },
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let mut wrong = Vec::new();
    let mut unknown = Vec::new();
    for round in 0..7 {
        for (username, samples) in [
            ("ada@example.com", &mut wrong),
            (format!("ghost{round}@example.com").as_str(), &mut unknown),
        ] {
            let started = harness.start().await;
            let began = Instant::now();
            let reply = harness
                .credentials(&started.session, username, "wrong guess")
                .await;
            samples.push(began.elapsed());
            assert_step(&reply, "credentials", Some("invalid_credentials"));
        }
    }
    let wrong = median(wrong);
    let unknown = median(unknown);
    let ratio = unknown.as_secs_f64() / wrong.as_secs_f64();
    assert!(
        (0.5..=2.0).contains(&ratio),
        "unknown {unknown:?}, wrong password {wrong:?}"
    );
    harness.finish().await;
}
