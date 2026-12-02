mod common;
mod signin_support;
mod tokens_support;

use hail_proto::Secret;
use hail_server::passwords::{self, HashSettings, PasswordHasher};
use signin_support::gate::recorder;
use signin_support::{
    FAST_HASH, Options, PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of,
};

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
    let refused = harness.attempt("ada@example.com", &"a".repeat(1025)).await;
    assert_step(&refused, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    let expanding = harness
        .attempt("ada@example.com", &"\u{fdfa}".repeat(32))
        .await;
    assert_step(&expanding, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs);
    let boundary = harness.attempt("ada@example.com", &"a".repeat(1024)).await;
    assert_step(&boundary, "credentials", Some("invalid_credentials"));
    assert_eq!(harness.signin.hasher().jobs(), jobs + 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unknown_names_and_passwordless_accounts_run_one_argon2_with_current_parameters() {
    let (calls, hook) = recorder();
    let harness = SigninHarness::with(Options {
        hook: Some(hook),
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    harness.user("sso@example.com", None, false).await;
    let current = (
        FAST_HASH.memory_kib,
        FAST_HASH.iterations,
        FAST_HASH.parallelism,
    );
    for username in ["ghost@example.com", "sso@example.com", "ada@example.com"] {
        calls.lock().unwrap().clear();
        let reply = harness.attempt(username, "wrong guess").await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
        let seen: Vec<(u32, u32, u32)> = calls
            .lock()
            .unwrap()
            .iter()
            .map(|call| (call.memory_kib, call.iterations, call.parallelism))
            .collect();
        assert_eq!(seen, vec![current], "{username}");
    }
    harness.finish().await;
}
