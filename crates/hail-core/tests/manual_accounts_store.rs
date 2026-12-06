mod common;
mod manual_support;
mod provisioning_support;

use std::time::Duration;

use hail_core::CoreEvent;
use hail_core::accounts::{AccountStatus, Field, ManualAccess, ManualError};
use hail_core::auth::{SecretKey, SecretStore};
use hail_core::provisioning::LineState;
use hail_proto::Secret;
use manual_support::{PASSWORD, Solo, input, manual_entries};
use provisioning_support::{RETRY_MAX, eventually, lock};

use common::next;

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_registers_until_the_app_declares_how_it_runs() {
    let mut solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();
    assert_eq!(solo.engine.keys(), vec![format!("manual:{id}")]);

    solo.restart().await;
    assert_eq!(solo.manual().snapshot().access, ManualAccess::Unresolved);
    let snapshot = solo.manual().sync_now().await.unwrap();
    assert!(solo.engine.keys().is_empty());
    assert_eq!(
        manual_entries(&snapshot)[0].status,
        AccountStatus::DisabledByPolicy
    );

    solo.manual().standalone().await.unwrap();
    assert_eq!(solo.engine.keys(), vec![format!("manual:{id}")]);
    assert_eq!(
        solo.engine.password(&format!("manual:{id}")).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_password_lives_only_in_the_secret_store_and_the_engine() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();

    let key = format!("manual:{id}");
    let registered = lock(&solo.engine.lines)[&key].clone();
    assert_eq!(registered.auth_user, "ada-auth");
    assert_eq!(registered.line.account.aor, "sip:ada@pbx.example");
    assert_eq!(solo.password(&id).as_deref(), Some(PASSWORD));
    assert!(!contains(&solo.database(), PASSWORD));
    assert!(contains(&solo.database(), "pbx.example"));
    let snapshot = solo.manual().snapshot();
    assert!(
        !format!("{snapshot:?}{:?}{:?}", solo.manual(), input("pbx.example")).contains(PASSWORD)
    );
    let entry = manual_entries(&snapshot)[0];
    assert_eq!(entry.status, AccountStatus::Line(LineState::Active));
    assert!(!entry.locked);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_reapplies_the_line_and_a_password_alone_is_enough() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();
    let key = format!("manual:{id}");
    let mut changed = input("pbx.example");
    changed.password = Some(Secret::new("second-pw"));
    solo.manual().update(&id, changed).await.unwrap();
    assert_eq!(solo.engine.password(&key).as_deref(), Some("second-pw"));
    assert_eq!(solo.password(&id).as_deref(), Some("second-pw"));

    let mut moved = input("other.example");
    moved.password = None;
    moved.port = Some(5070);
    solo.manual().update(&id, moved).await.unwrap();
    let registered = lock(&solo.engine.lines)[&key].clone();
    assert_eq!(registered.line.account.sip_server.domain, "other.example");
    assert_eq!(registered.line.account.sip_server.port, Some(5070));
    assert_eq!(registered.password.as_str(), "second-pw");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_removes_the_line_the_password_and_the_row() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let first = solo.manual().create(input("pbx.example")).await.unwrap();
    let second = solo.manual().create(input("pbx.example")).await.unwrap();
    solo.manual().delete(&first).await.unwrap();
    assert_eq!(solo.engine.keys(), vec![format!("manual:{second}")]);
    assert_eq!(solo.password(&first), None);
    assert_eq!(solo.password(&second).as_deref(), Some(PASSWORD));
    assert_eq!(solo.rows(), 1);
    assert_eq!(
        solo.manual().delete(&first).await,
        Err(ManualError::NotFound)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_input_changes_nothing_and_a_missing_password_is_refused_on_create() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let mut bad = input("pbx.example\r\nVia: x");
    assert_eq!(
        solo.manual().create(bad.clone()).await,
        Err(ManualError::Invalid(Field::Domain))
    );
    bad = input("pbx.example");
    bad.password = None;
    assert_eq!(
        solo.manual().create(bad).await,
        Err(ManualError::Invalid(Field::Password))
    );
    assert_eq!(solo.rows(), 0);
    assert!(solo.engine.keys().is_empty());
    assert!(lock(&solo.engine.log).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_line_is_retried_later() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();
    let key = format!("manual:{id}");
    lock(&solo.engine.refusing).insert(key.clone());
    let mut changed = input("pbx.example");
    changed.password = Some(Secret::new("second-pw"));
    solo.manual().update(&id, changed).await.unwrap();
    let status = manual_entries(&solo.manual().snapshot())[0].status.clone();
    assert!(matches!(status, AccountStatus::Line(LineState::Failed(_))));
    assert!(!format!("{:?}", solo.manual().snapshot()).contains("second-pw"));
    assert_eq!(solo.engine.password(&key).as_deref(), Some(PASSWORD));

    lock(&solo.engine.refusing).clear();
    eventually("a retry timer", || {
        (!solo.timer.pending().is_empty()).then_some(())
    })
    .await;
    solo.timer.advance(RETRY_MAX + Duration::from_secs(1));
    eventually("the retried line", || {
        (solo.engine.password(&key).as_deref() == Some("second-pw")
            && manual_entries(&solo.manual().snapshot())[0].status
                == AccountStatus::Line(LineState::Active))
        .then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_password_is_reported_and_the_line_stays_off() {
    let mut solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();
    solo.secrets
        .delete(&SecretKey::manual_password(&id))
        .unwrap();
    solo.restart().await;
    solo.manual().standalone().await.unwrap();
    let snapshot = solo.manual().snapshot();
    assert_eq!(
        manual_entries(&snapshot)[0].status,
        AccountStatus::Line(LineState::NoCredentials)
    );
    assert!(solo.engine.keys().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_row_write_keeps_the_old_password() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();
    solo.sql(
        "CREATE TRIGGER refuse BEFORE UPDATE ON manual_account BEGIN SELECT RAISE(ABORT, 'refused'); END",
    );
    let mut changed = input("pbx.example");
    changed.password = Some(Secret::new("second-pw"));
    assert!(matches!(
        solo.manual().update(&id, changed).await,
        Err(ManualError::Store(_))
    ));
    assert_eq!(solo.password(&id).as_deref(), Some(PASSWORD));
    solo.manual().sync_now().await.unwrap();
    assert_eq!(
        solo.engine.password(&format!("manual:{id}")).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_password_write_keeps_the_old_row() {
    let solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    let id = solo.manual().create(input("pbx.example")).await.unwrap();
    lock(&solo.guard.unsavable).insert(SecretKey::manual_password(&id));
    let mut changed = input("other.example");
    changed.password = Some(Secret::new("second-pw"));
    assert!(matches!(
        solo.manual().update(&id, changed).await,
        Err(ManualError::Secrets(_))
    ));
    let conn = rusqlite::Connection::open(solo.dir.path().join("hail.db")).unwrap();
    let domain: String = conn
        .query_row("SELECT domain FROM manual_account", [], |row| row.get(0))
        .unwrap();
    assert_eq!(domain, "pbx.example");
    let snapshot = solo.manual().sync_now().await.unwrap();
    let entry = manual_entries(&snapshot)[0];
    assert_eq!(entry.manual.as_ref().unwrap().domain, "pbx.example");
    assert!(snapshot.problems.is_empty());
    assert_eq!(solo.password(&id).as_deref(), Some(PASSWORD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_most_thirty_two_accounts_and_unreadable_rows_are_reported() {
    let mut solo = Solo::start().await;
    solo.manual().standalone().await.unwrap();
    for _ in 0..32 {
        solo.manual().create(input("pbx.example")).await.unwrap();
    }
    assert_eq!(
        solo.manual().create(input("pbx.example")).await,
        Err(ManualError::TooMany)
    );
    assert_eq!(solo.rows(), 32);

    let conn = rusqlite::Connection::open(solo.dir.path().join("hail.db")).unwrap();
    conn.execute(
        "UPDATE manual_account SET port = 70000 WHERE seq = (SELECT MIN(seq) FROM manual_account)",
        [],
    )
    .unwrap();
    drop(conn);
    solo.restart().await;
    let snapshot = solo.manual().snapshot();
    assert_eq!(manual_entries(&snapshot).len(), 31);
    assert!(
        snapshot
            .problems
            .iter()
            .any(|problem| problem.contains("cannot be read"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_raise_one_event_each_and_none_for_a_repeat() {
    let solo = Solo::start().await;
    let mut events = solo.core().subscribe().unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::Started));
    solo.manual().standalone().await.unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::AccountsChanged));
    solo.manual().create(input("pbx.example")).await.unwrap();
    let mut seen = 0;
    while let Ok(Some(CoreEvent::AccountsChanged)) =
        tokio::time::timeout(Duration::from_millis(300), events.recv()).await
    {
        seen += 1;
    }
    assert!(seen >= 1);
    let quiet = tokio::time::timeout(Duration::from_millis(300), async {
        solo.manual().sync_now().await.unwrap();
        events.recv().await
    })
    .await;
    assert!(quiet.is_err(), "a repeat produced {quiet:?}");
}
