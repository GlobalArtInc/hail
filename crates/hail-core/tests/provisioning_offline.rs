mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_core::provisioning::{LineState, ProvisioningStatus};
use provisioning_support::{Lab, account, lock, profile};

const FIRST: &str = "pbx-first-4c1d97";
const SECOND: &str = "pbx-second-82ab03";
const WEEK: Duration = Duration::from_secs(7 * 86_400);

async fn provisioned() -> Lab {
    let lab = Lab::start(
        profile(vec![
            account("first", "pbx.example"),
            account("second", "pbx.example"),
        ]),
        &[("first", FIRST), ("second", SECOND)],
    )
    .await;
    lab.active(&["first", "second"]).await;
    lab
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_server_leaves_lines_passwords_and_cache_in_place_across_a_restart() {
    let mut lab = provisioned().await;
    lab.server.stop();
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
    assert_eq!(lab.cached_rows(), 3);
    let calls = lab.log().len();

    lab.halt().await;
    lock(&lab.engine.lines).clear();
    lab.launch();
    lab.active(&["first", "second"]).await;
    lab.settled("offline after the restart", |snapshot| {
        snapshot.status == ProvisioningStatus::Offline
    })
    .await;
    assert_eq!(lab.engine.password("second").as_deref(), Some(SECOND));
    assert_eq!(lab.log()[calls..], ["apply first", "apply second"]);
    assert_eq!(lab.cached_rows(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lines_pause_when_the_grace_period_ends_and_return_with_the_server() {
    let lab = provisioned().await;
    lab.server.fake.failing.store(true, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);

    lab.clock.advance(WEEK - Duration::from_secs(60));
    lab.timer.advance(WEEK - Duration::from_secs(60));
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);

    lab.clock.advance(Duration::from_secs(61));
    lab.timer.advance(Duration::from_secs(61));
    lab.settled("the grace period over", |snapshot| {
        snapshot.status == ProvisioningStatus::GraceExpired
            && snapshot
                .accounts
                .iter()
                .all(|account| account.state == LineState::Paused)
    })
    .await;
    assert!(lab.engine.keys().is_empty());
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
    assert_eq!(lab.cached_rows(), 3);

    lab.server.fake.failing.store(false, Ordering::SeqCst);
    lab.provisioning().sync_now().await.unwrap();
    lab.active(&["first", "second"]).await;
    assert_eq!(lab.status(), ProvisioningStatus::Online);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_profile_extends_the_grace_in_memory_and_in_the_cache() {
    let mut lab = provisioned().await;
    let days = |count: u64| Duration::from_secs(count * 86_400);
    lab.clock.advance(days(6));
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.status(), ProvisioningStatus::Online);

    lab.server.fake.failing.store(true, Ordering::SeqCst);
    lab.clock.advance(days(2));
    lab.provisioning().sync_now().await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(lab.status(), ProvisioningStatus::Offline);
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);

    lab.halt().await;
    lock(&lab.engine.lines).clear();
    lab.launch();
    lab.active(&["first", "second"]).await;
    lab.settled("offline after the restart", |snapshot| {
        snapshot.status == ProvisioningStatus::Offline
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_cache_is_not_applied_and_does_not_stop_the_start() {
    let mut lab = provisioned().await;
    lab.halt().await;
    let conn = rusqlite::Connection::open(lab.dir.path().join("hail.db")).unwrap();
    conn.execute(
        "UPDATE provisioning_profile SET body = '{\"schema_version\": 1'",
        [],
    )
    .unwrap();
    drop(conn);
    lab.server.stop();
    lock(&lab.engine.lines).clear();
    lab.launch();
    lab.settled("offline with the damaged cache", |snapshot| {
        snapshot.status == ProvisioningStatus::Offline
            && snapshot
                .problems
                .iter()
                .any(|problem| problem.contains("cannot be used"))
    })
    .await;
    assert!(lab.engine.keys().is_empty());
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
}
