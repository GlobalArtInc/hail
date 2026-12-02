mod common;
mod signin_support;
mod tokens_support;

use std::sync::atomic::Ordering;
use std::time::Duration as StdDuration;

use hail_proto::Secret;
use hail_server::passwords::{self, PolicyCheck, Reset};
use hail_server::store::audit::AuditActor;
use hail_server::store::users;
use signin_support::{
    Options, PASSWORD, SigninHarness, Started, assert_oauth_error, assert_step, code_of, gate,
    next_form, wait,
};
use sqlx::PgConnection;
use tokens_support::{DESKTOP_CLIENT, Reply, assert_invalid_grant};

const GATE_WAITING: &str = "select count(*) from pg_locks where locktype = 'advisory' \
     and objid = 7001 and not granted \
     and database = (select oid from pg_database where datname = current_database())";
const RESET_WAITING: &str = "select count(*) from pg_stat_activity \
     where datname = current_database() and wait_event_type = 'Lock' \
     and query like 'insert into user_password%'";
const CHANGE_WAITING: &str = "select count(*) from pg_stat_activity \
     where datname = current_database() and wait_event_type = 'Lock' \
     and query like 'update user_password%'";

async fn hold_new_codes(harness: &SigninHarness) -> PgConnection {
    sqlx::query(
        "create function hold_code() returns trigger language plpgsql as $$ begin \
         perform pg_advisory_lock_shared(7001); perform pg_advisory_unlock_shared(7001); \
         return new; end $$",
    )
    .execute(&harness.pool)
    .await
    .unwrap();
    sqlx::query(
        "create trigger hold_code after insert on authorization_code \
         for each row execute function hold_code()",
    )
    .execute(&harness.pool)
    .await
    .unwrap();
    let mut gate = harness.database.connection().await;
    sqlx::query("select pg_advisory_lock(7001)")
        .execute(&mut gate)
        .await
        .unwrap();
    gate
}

async fn open(gate: &mut PgConnection) {
    sqlx::query("select pg_advisory_unlock(7001)")
        .execute(gate)
        .await
        .unwrap();
}

async fn wait_for(harness: &SigninHarness, sql: &'static str) {
    for _ in 0..1000 {
        if harness.count(sql).await > 0 {
            return;
        }
        tokio::time::sleep(StdDuration::from_millis(20)).await;
    }
    panic!("timed out waiting for {sql}");
}

fn sign_in_held(
    harness: &SigninHarness,
    started: &Started,
    username: &str,
) -> tokio::task::JoinHandle<Reply> {
    let form = next_form(
        "hail-desktop",
        &started.session,
        &[("username", username), ("password", PASSWORD)],
    );
    let router = harness.router.clone();
    tokio::spawn(async move {
        tokens_support::send(
            &router,
            tokens_support::form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT)),
        )
        .await
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reset_revokes_a_code_issued_while_it_waited_for_the_password_row() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    let mut gate = hold_new_codes(&harness).await;
    let pending = sign_in_held(&harness, &started, "ada@example.com");
    wait_for(&harness, GATE_WAITING).await;
    let fresh = Secret::new("a brand new secret");
    let (reset, ()) = tokio::join!(
        passwords::reset_password(
            &harness.pool,
            &harness.scope,
            harness.signin.hasher(),
            Reset {
                user_id: ada,
                password: &fresh,
                must_change: false,
                policy: PolicyCheck::Skip,
                actor: AuditActor::System,
            },
        ),
        async {
            wait_for(&harness, RESET_WAITING).await;
            open(&mut gate).await;
        }
    );
    assert_eq!(reset.unwrap().deleted_codes, 1);
    let code = code_of(&pending.await.unwrap());
    assert_invalid_grant(&harness.exchange(&code, &started.verifier).await);
    drop(gate);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_forced_change_revokes_a_code_issued_while_it_waited_for_the_password_row() {
    let harness = SigninHarness::new().await;
    let bob = harness.user("bob@example.com", Some(PASSWORD), true).await;
    let changing = harness.start().await;
    let reply = harness
        .credentials(&changing.session, "bob@example.com", PASSWORD)
        .await;
    signin_support::assert_step(&reply, "change_password", None);
    sqlx::query("update user_password set must_change = false")
        .execute(&harness.pool)
        .await
        .unwrap();
    users::set_must_change_password(&harness.pool, &harness.scope, bob, false)
        .await
        .unwrap();
    let signing = harness.start().await;
    let mut gate = hold_new_codes(&harness).await;
    let pending = sign_in_held(&harness, &signing, "bob@example.com");
    wait_for(&harness, GATE_WAITING).await;
    let (changed, ()) = tokio::join!(
        harness.submit(
            &changing.session,
            &[
                ("new_password", "a fresh new secret"),
                ("confirm_password", "a fresh new secret"),
            ],
        ),
        async {
            wait_for(&harness, CHANGE_WAITING).await;
            open(&mut gate).await;
        }
    );
    code_of(&changed);
    let code = code_of(&pending.await.unwrap());
    assert_invalid_grant(&harness.exchange(&code, &signing.verifier).await);
    drop(gate);
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_right_password_for_a_session_settled_meanwhile_gives_its_reservation_back() {
    let (gate, hook) = gate();
    let harness = SigninHarness::with(Options {
        hook: Some(hook),
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    gate.armed.store(true, Ordering::SeqCst);
    let pending = sign_in_held(&harness, &started, "ada@example.com");
    wait(&gate, |gate| &gate.entered).await;
    let form = next_form(
        "hail-desktop",
        &started.session,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    );
    assert_oauth_error(&harness.post(&form, None).await, 400, "invalid_request");
    wait(&gate, |gate| &gate.release).await;
    assert_oauth_error(&pending.await.unwrap(), 400, "invalid_session");
    assert_eq!(
        harness.count("select count(*) from signin_failure").await,
        0
    );
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_attempt_cancelled_before_its_verdict_gives_back_only_its_own_reservation() {
    let (gate, hook) = gate();
    let harness = SigninHarness::with(Options {
        hook: Some(hook),
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let started = harness.start().await;
    for _ in 0..3 {
        let reply = harness
            .credentials(&started.session, "ada@example.com", "wrong guess")
            .await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
    }
    let local = harness.network_key("ada@example.com", None).await;
    let name = harness.name_key("ada@example.com").await;
    gate.armed.store(true, Ordering::SeqCst);
    let pending = sign_in_held(&harness, &started, "ada@example.com");
    wait(&gate, |gate| &gate.entered).await;
    assert_eq!(harness.failures(&local).await.unwrap().count, 4);
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    wait(&gate, |gate| &gate.release).await;
    for _ in 0..1000 {
        if harness.failures(&local).await.map(|state| state.count) == Some(3) {
            break;
        }
        tokio::time::sleep(StdDuration::from_millis(20)).await;
    }
    assert_eq!(harness.failures(&local).await.unwrap().count, 3);
    assert_eq!(harness.failures(&name).await.unwrap().count, 3);
    assert_eq!(
        harness
            .count("select failed_inputs::bigint from signin_session")
            .await,
        3
    );
    harness.finish().await;
}
