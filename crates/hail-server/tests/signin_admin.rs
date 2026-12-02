mod common;
mod signin_support;
mod tokens_support;

use std::sync::Arc;
use std::time::Duration as StdDuration;

use axum::http::StatusCode;
use hail_proto::Secret;
use hail_server::discovery::PluginRegistry;
use hail_server::passwords::{
    self, PasswordError, PasswordPolicy, PolicyCheck, PolicyViolation, Reset,
};
use hail_server::signin::SigninService;
use hail_server::store::audit::AuditActor;
use hail_server::store::{StoreError, signin_keys};
use signin_support::{
    FAST_HASH, Options, PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of,
    next_form, recorder,
};
use tokens_support::{DESKTOP_CLIENT, assert_invalid_grant, assert_invalid_token};
use uuid::Uuid;

const ROUNDS: usize = 300;
const LIMIT: StdDuration = StdDuration::from_secs(20);

fn service(harness: &SigninHarness) -> SigninService {
    SigninService::new(
        harness.tokens.clone(),
        Arc::new(PluginRegistry::stage_one()),
        hail_server::passwords::PasswordHasher::new(&FAST_HASH).unwrap(),
        harness.secrets.clone(),
        Options::default().settings,
    )
    .unwrap()
}

async fn forget_key(harness: &SigninHarness) {
    signin_keys::delete(&harness.pool, &harness.scope)
        .await
        .unwrap();
    sqlx::query("delete from secret where purpose = 'signin_failure_key'")
        .execute(&harness.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reset_checks_the_policy_and_signs_the_user_out_everywhere() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    let admin = harness.user("admin@example.com", None, false).await;
    let first = harness.sign_in("ada@example.com", PASSWORD).await;
    let second = harness.sign_in("ada@example.com", PASSWORD).await;
    let (pending, verifier) = {
        let started = harness.start().await;
        let reply = harness
            .credentials(&started.session, "ada@example.com", PASSWORD)
            .await;
        (code_of(&reply), started.verifier)
    };
    let policy = PasswordPolicy::default();
    let weak = passwords::reset_password(
        &harness.pool,
        &harness.scope,
        harness.signin.hasher(),
        Reset {
            user_id: ada,
            password: &Secret::new("short"),
            must_change: true,
            policy: PolicyCheck::Enforce(&policy),
            actor: AuditActor::System,
        },
    )
    .await;
    assert!(matches!(
        weak,
        Err(PasswordError::Policy(PolicyViolation::TooShort))
    ));
    assert_eq!(harness.device(&first.access).await.status, StatusCode::OK);

    let reset = passwords::reset_password(
        &harness.pool,
        &harness.scope,
        harness.signin.hasher(),
        Reset {
            user_id: ada,
            password: &Secret::new("a temporary secret"),
            must_change: true,
            policy: PolicyCheck::Enforce(&policy),
            actor: AuditActor::User(admin),
        },
    )
    .await
    .unwrap();
    assert_eq!((reset.revoked_sessions, reset.deleted_codes), (2, 1));
    assert!(reset.record.must_change);
    for issued in [&first, &second] {
        assert_invalid_token(&harness.device(&issued.access).await);
    }
    assert_invalid_grant(&harness.exchange(&pending, &verifier).await);
    assert_eq!(harness.audit("password_reset").await.len(), 1);
    let started = harness.start().await;
    let reply = harness
        .credentials(&started.session, "ada@example.com", "a temporary secret")
        .await;
    assert_step(&reply, "change_password", None);

    let skipped = passwords::reset_password(
        &harness.pool,
        &harness.scope,
        harness.signin.hasher(),
        Reset {
            user_id: ada,
            password: &Secret::new("admin"),
            must_change: false,
            policy: PolicyCheck::Skip,
            actor: AuditActor::System,
        },
    )
    .await;
    assert!(skipped.is_ok());
    let actors: Vec<String> = sqlx::query_scalar(
        "select actor from audit_event where action = 'password_reset' order by at, id",
    )
    .fetch_all(&harness.pool)
    .await
    .unwrap();
    assert_eq!(actors, vec![format!("user:{admin}"), "system".to_owned()]);
    let missing = passwords::reset_password(
        &harness.pool,
        &harness.scope,
        harness.signin.hasher(),
        Reset {
            user_id: Uuid::now_v7(),
            password: &Secret::new(PASSWORD),
            must_change: false,
            policy: PolicyCheck::Skip,
            actor: AuditActor::System,
        },
    )
    .await;
    assert!(matches!(missing, Err(PasswordError::UnknownUser)));
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn verify_runs_a_dummy_hash_for_a_missing_password() {
    let (calls, hook) = recorder();
    let harness = SigninHarness::with(Options {
        hook: Some(hook),
        ..Options::default()
    })
    .await;
    let sso = harness.user("sso@example.com", None, false).await;
    let verified = passwords::verify(
        &harness.pool,
        &harness.scope,
        harness.signin.hasher(),
        sso,
        &Secret::new(PASSWORD),
    )
    .await
    .unwrap();
    assert!(!verified);
    assert_eq!(calls.lock().unwrap().len(), 1);
    harness.finish().await;
}

fn deadlocked(error: &StoreError) -> bool {
    matches!(error, StoreError::Rejected { code } if code == "40P01")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_admin_reset_and_a_forced_change_never_deadlock() {
    let harness = SigninHarness::with(Options {
        connections: 16,
        ..Options::default()
    })
    .await;
    let bob = harness.user("bob@example.com", Some(PASSWORD), true).await;
    for round in 0..ROUNDS {
        passwords::reset_password(
            &harness.pool,
            &harness.scope,
            harness.signin.hasher(),
            Reset {
                user_id: bob,
                password: &Secret::new(PASSWORD),
                must_change: true,
                policy: PolicyCheck::Skip,
                actor: AuditActor::System,
            },
        )
        .await
        .unwrap();
        let started = harness.start().await;
        let reply = harness
            .credentials(&started.session, "bob@example.com", PASSWORD)
            .await;
        assert_step(&reply, "change_password", None);
        let form = next_form(
            "hail-desktop",
            &started.session,
            &[
                ("new_password", "a round new secret"),
                ("confirm_password", "a round new secret"),
            ],
        );
        let router = harness.router.clone();
        let change = tokio::spawn(async move {
            tokens_support::send(
                &router,
                tokens_support::form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT)),
            )
            .await
        });
        let reset = tokio::time::timeout(
            LIMIT,
            passwords::reset_password(
                &harness.pool,
                &harness.scope,
                harness.signin.hasher(),
                Reset {
                    user_id: bob,
                    password: &Secret::new(PASSWORD),
                    must_change: true,
                    policy: PolicyCheck::Skip,
                    actor: AuditActor::System,
                },
            ),
        )
        .await
        .unwrap_or_else(|_| panic!("round {round}: the reset hung"));
        match reset {
            Ok(_) => {}
            Err(PasswordError::Store(error)) if deadlocked(&error) => {
                panic!("round {round}: the reset deadlocked")
            }
            Err(error) => panic!("round {round}: the reset failed: {error}"),
        }
        let changed = tokio::time::timeout(LIMIT, change)
            .await
            .unwrap_or_else(|_| panic!("round {round}: the change hung"))
            .unwrap();
        match changed.status {
            StatusCode::OK => {
                code_of(&changed);
            }
            StatusCode::BAD_REQUEST => assert_oauth_error(&changed, 400, "invalid_session"),
            other => panic!(
                "round {round}: the change answered {other}: {}",
                changed.summary()
            ),
        }
    }
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_replicas_create_one_failure_key() {
    let harness = SigninHarness::new().await;
    forget_key(&harness).await;
    let (one, two) = (service(&harness), service(&harness));
    let (first, second) = tokio::join!(one.prepare(), two.prepare());
    first.unwrap();
    second.unwrap();
    assert_eq!(harness.count("select count(*) from signin_key").await, 1);
    assert_eq!(
        harness
            .count("select count(*) from secret where purpose = 'signin_failure_key'")
            .await,
        1
    );
    let scope = &harness.scope;
    let left = one.failure_key(scope).await.unwrap().name(scope, "ada");
    let right = two.failure_key(scope).await.unwrap().name(scope, "ada");
    assert_eq!(left, right);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_new_failure_key_starts_counters_afresh_and_a_lost_one_fails_closed() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    for _ in 0..4 {
        let reply = harness
            .credentials(&started.session, "ada@example.com", "wrong guess")
            .await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
    }
    let scope = &harness.scope;
    let old_key = harness.network_key("ada@example.com", None).await;
    assert_eq!(harness.failures(&old_key).await.unwrap().count, 4);

    forget_key(&harness).await;
    let fresh = service(&harness);
    fresh.prepare().await.unwrap();
    let new_key = fresh.failure_key(scope).await.unwrap().network(
        scope,
        "ada@example.com",
        &hail_server::signin::NetworkGroup::Unknown,
    );
    assert_ne!(new_key, old_key);
    assert!(harness.failures(&new_key).await.is_none());

    sqlx::query("delete from secret where purpose = 'signin_failure_key'")
        .execute(&harness.pool)
        .await
        .unwrap();
    let lost = service(&harness).prepare().await;
    assert!(lost.is_err(), "a lost key must stop the start");
    harness.finish().await;
}
