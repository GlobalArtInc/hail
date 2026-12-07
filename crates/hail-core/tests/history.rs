mod common;

use std::time::{Duration, SystemTime};

use common::{TempDir, next};
use hail_core::history::{HistoryAccount, HistoryKind, HistoryLimits, HistoryQuery, NewEntry};
use hail_core::{Core, CoreConfig, CoreEvent};

fn entry(call_id: u64, started: SystemTime) -> NewEntry {
    NewEntry {
        call_id,
        account: HistoryAccount::manual("home"),
        kind: HistoryKind::Missed,
        peer: "sip:100@pbx.example".to_owned(),
        display_name: None,
        started,
        duration: Duration::ZERO,
        connected: false,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    }
}

#[tokio::test]
async fn history_survives_a_restart_and_a_redelivered_end_is_not_recorded_again() {
    let dir = TempDir::new();
    let started = SystemTime::now() - Duration::from_secs(60);
    {
        let core = Core::start(CoreConfig::new(dir.path())).unwrap();
        assert!(core.history().record(entry(3, started)).await.unwrap());
        core.shutdown().await.unwrap();
    }
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let history = core.history();
    assert!(!history.record(entry(3, started)).await.unwrap());
    let page = history.page(HistoryQuery::first(10)).await.unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].kind, HistoryKind::Missed);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn subscribers_hear_about_new_deleted_and_cleared_entries() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut events = core.subscribe().unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::Started));
    let history = core.history();
    let started = SystemTime::now() - Duration::from_secs(60);
    history.record(entry(1, started)).await.unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::HistoryChanged));
    history.record(entry(1, started)).await.unwrap();
    let id = history.page(HistoryQuery::first(1)).await.unwrap().entries[0].id;
    history.delete(id).await.unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::HistoryChanged));
    history.clear().await.unwrap();
    history.record(entry(2, started)).await.unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::HistoryChanged));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_count_limit_given_to_the_core_is_enforced() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let history = core
        .history_with(HistoryLimits {
            max_entries: 2,
            max_age: Duration::from_secs(3600),
        })
        .unwrap();
    for call in 1..=4u64 {
        let started = SystemTime::now() - Duration::from_secs(100 - call);
        history.record(entry(call, started)).await.unwrap();
    }
    let page = history.page(HistoryQuery::first(10)).await.unwrap();
    let ids: Vec<u64> = page.entries.iter().map(|entry| entry.call_id).collect();
    assert_eq!(ids, [4, 3]);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_purge_removes_the_history_of_one_issuer_only() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut events = core.subscribe().unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::Started));
    let history = core.history();
    let started = SystemTime::now() - Duration::from_secs(60);
    let accounts = [
        HistoryAccount::provisioned("https://hail.example", "first"),
        HistoryAccount::provisioned("https://other.example", "first"),
        HistoryAccount::manual("home"),
    ];
    for (call, account) in (1..).zip(accounts) {
        let recorded = NewEntry {
            account,
            ..entry(call, started)
        };
        assert!(history.record(recorded).await.unwrap());
        assert_eq!(next(&mut events).await, Some(CoreEvent::HistoryChanged));
    }
    assert_eq!(
        history.purge_issuer("https://hail.example").await.unwrap(),
        1
    );
    assert_eq!(next(&mut events).await, Some(CoreEvent::HistoryChanged));
    assert_eq!(
        history.purge_issuer("https://hail.example").await.unwrap(),
        0
    );
    history.record(entry(4, started)).await.unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::HistoryChanged));
    let page = history.page(HistoryQuery::first(10)).await.unwrap();
    let mut ids: Vec<u64> = page.entries.iter().map(|entry| entry.call_id).collect();
    ids.sort_unstable();
    assert_eq!(ids, [2, 3, 4]);
    core.shutdown().await.unwrap();
}
