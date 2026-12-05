mod common;
mod signin_support;
mod tokens_support;

use hail_proto::Secret;
use hail_server::passwords::{self, PolicyCheck, Reset};
use hail_server::signin::{LockoutPolicy, NetworkGroup, SigninSettings};
use hail_server::store::audit::AuditActor;
use hail_server::store::users;
use signin_support::{
    Options, PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of, fail,
    without_session,
};
use time::Duration;

const HOME: &str = "198.51.100.7:4000";
const HOME_NEIGHBOUR: &str = "198.51.100.200:4000";
const ELSEWHERE: &str = "203.0.113.5:4000";
const NAME_THRESHOLD: u32 = 12;

async fn name_limited() -> SigninHarness {
    SigninHarness::with(Options {
        settings: SigninSettings {
            policy: Default::default(),
            lockout: LockoutPolicy {
                name_threshold: NAME_THRESHOLD,
                ..LockoutPolicy::default()
            },
        },
        ..Options::default()
    })
    .await
}

async fn lock_the_name(harness: &SigninHarness) {
    for network in 1..=4 {
        fail(
            harness,
            "ada@example.com",
            3,
            &format!("192.0.{network}.1:4000"),
        )
        .await;
    }
    let name = harness.name_key("ada@example.com").await;
    assert!(
        harness
            .failures(&name)
            .await
            .unwrap()
            .locked_until
            .is_some()
    );
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_name_lock_renews_for_networks_without_a_recent_sign_in() {
    let harness = name_limited().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    lock_the_name(&harness).await;
    harness
        .clock
        .advance(Duration::minutes(15) + Duration::seconds(1));
    fail(&harness, "ada@example.com", 1, "192.0.9.1:4000").await;
    let refused = harness
        .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
        .await;
    assert_step(&refused, "credentials", Some("invalid_credentials"));
    let name = harness.name_key("ada@example.com").await;
    let renewed = harness.failures(&name).await.unwrap();
    assert_eq!(renewed.count, 13);
    assert_eq!(
        renewed.locked_until.unwrap() - harness.tokens.now(),
        Duration::minutes(15)
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_network_with_a_recent_sign_in_passes_the_name_lock_and_answers_alike() {
    let harness = name_limited().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    lock_the_name(&harness).await;
    let known = harness
        .attempt_from("ada@example.com", "wrong guess", HOME)
        .await;
    let unknown = harness
        .attempt_from("ada@example.com", "wrong guess", ELSEWHERE)
        .await;
    assert_step(&known, "credentials", Some("invalid_credentials"));
    assert_eq!(known.status, unknown.status);
    assert_eq!(known.headers, unknown.headers);
    assert_eq!(without_session(&known.body), without_session(&unknown.body));
    let refused = harness
        .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
        .await;
    assert_step(&refused, "credentials", Some("invalid_credentials"));
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME_NEIGHBOUR)
            .await,
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_sign_in_from_a_known_network_leaves_the_name_counter_alone() {
    let harness = name_limited().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    fail(&harness, "ada@example.com", 3, ELSEWHERE).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    let name = harness.name_key("ada@example.com").await;
    assert_eq!(harness.failures(&name).await.unwrap().count, 3);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_the_twenty_latest_networks_of_a_user_are_kept() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    harness.user("bob@example.com", Some(PASSWORD), false).await;
    code_of(
        &harness
            .attempt_from("bob@example.com", PASSWORD, HOME)
            .await,
    );
    for network in 1..=21 {
        let peer = format!("192.0.{network}.1:4000");
        code_of(
            &harness
                .attempt_from("ada@example.com", PASSWORD, &peer)
                .await,
        );
        harness.clock.advance(Duration::seconds(1));
    }
    assert_eq!(
        harness.count("select count(*) from known_network").await,
        21
    );
    assert!(
        harness
            .known_since("ada@example.com", "192.0.1.1:4000")
            .await
            .is_none()
    );
    assert!(
        harness
            .known_since("ada@example.com", "192.0.2.1:4000")
            .await
            .is_some()
    );
    assert!(harness.known_since("bob@example.com", HOME).await.is_some());
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_an_admin_reset_forgets_the_name_counter_and_the_known_networks() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    fail(&harness, "ada@example.com", 3, ELSEWHERE).await;
    let name = harness.name_key("ada@example.com").await;
    let local = harness
        .network_key("ada@example.com", Some(ELSEWHERE))
        .await;
    passwords::set_password(
        &harness.pool,
        &harness.scope,
        harness.signin.hasher(),
        ada,
        &Secret::new("an own new secret"),
        false,
    )
    .await
    .unwrap();
    assert_eq!(harness.failures(&name).await.unwrap().count, 3);
    assert!(harness.known_since("ada@example.com", HOME).await.is_some());

    let reset = harness
        .reset(Reset {
            user_id: ada,
            password: &Secret::new("a temporary secret"),
            must_change: false,
            policy: PolicyCheck::Skip,
            actor: AuditActor::System,
            end_sessions: true,
            context: None,
        })
        .await
        .unwrap();
    assert_eq!(reset.forgotten_networks, 1);
    assert!(harness.failures(&name).await.is_none());
    assert!(harness.known_since("ada@example.com", HOME).await.is_none());
    assert_eq!(harness.failures(&local).await.unwrap().count, 3);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn cleanup_forgets_a_network_once_its_last_sign_in_is_the_ttl_old() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    harness.clock.advance(Duration::seconds(1));
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
            .await,
    );
    harness
        .clock
        .advance(Duration::days(90) - Duration::seconds(1));
    let cleanup = harness.signin.clean_up().await.unwrap();
    assert_eq!(cleanup.known_networks, 1);
    assert!(harness.known_since("ada@example.com", HOME).await.is_none());
    assert!(
        harness
            .known_since("ada@example.com", ELSEWHERE)
            .await
            .is_some()
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sign_ins_without_a_client_address_record_no_network() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    harness.sign_in("ada@example.com", PASSWORD).await;
    assert_eq!(harness.count("select count(*) from known_network").await, 0);
    let key = harness.signin.failure_key(&harness.scope).await.unwrap();
    let scope = &harness.scope;
    let home = NetworkGroup::of(Some(HOME.parse::<std::net::SocketAddr>().unwrap().ip()));
    let known = key.known_network(scope, "ada@example.com", &home).unwrap();
    assert_ne!(known, key.network(scope, "ada@example.com", &home));
    assert_ne!(known, key.name(scope, "ada@example.com"));
    assert!(
        key.known_network(scope, "ada@example.com", &NetworkGroup::Unknown)
            .is_none()
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_right_password_of_a_disabled_account_records_no_network() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    users::disable(&harness.pool, &harness.scope, ada)
        .await
        .unwrap();
    let reply = harness
        .attempt_from("ada@example.com", PASSWORD, HOME)
        .await;
    assert_oauth_error(&reply, 403, "access_denied");
    assert!(harness.known_since("ada@example.com", HOME).await.is_none());
    assert_eq!(harness.count("select count(*) from known_network").await, 0);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn trimming_skips_a_network_another_transaction_holds_until_the_next_sign_in() {
    let harness = SigninHarness::with(Options {
        settings: SigninSettings {
            policy: Default::default(),
            lockout: LockoutPolicy {
                known_networks_per_user: 1,
                ..LockoutPolicy::default()
            },
        },
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, HOME)
            .await,
    );
    harness.clock.advance(Duration::seconds(1));
    let held = harness.known_key("ada@example.com", HOME).await;
    let mut holder = harness.pool.begin().await.unwrap();
    sqlx::query("select 1 from known_network where org_id = $1 and network_key = $2 for update")
        .bind(harness.scope.org_id())
        .bind(held.as_slice())
        .execute(&mut *holder)
        .await
        .unwrap();
    let reply = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        harness.attempt_from("ada@example.com", PASSWORD, ELSEWHERE),
    )
    .await
    .expect("the sign-in waited for a known network another transaction holds");
    code_of(&reply);
    holder.rollback().await.unwrap();
    assert!(harness.known_since("ada@example.com", HOME).await.is_some());
    harness.clock.advance(Duration::seconds(1));
    code_of(
        &harness
            .attempt_from("ada@example.com", PASSWORD, ELSEWHERE)
            .await,
    );
    assert!(harness.known_since("ada@example.com", HOME).await.is_none());
    assert!(
        harness
            .known_since("ada@example.com", ELSEWHERE)
            .await
            .is_some()
    );
    harness.finish().await;
}
