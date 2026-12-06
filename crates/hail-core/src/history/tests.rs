use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::auth::{Clock, ManualClock};
use crate::call_model::{AccountRef, CallId, CallRecord, Direction, EndReason};
use crate::events::{CoreEvent, EventBus, EventSubscription};
use crate::history::{
    CallTiming, History, HistoryAccount, HistoryCursor, HistoryError, HistoryKind, HistoryLimits,
    HistoryQuery, NewEntry,
};
use crate::store::Store;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Lab {
    pub(super) history: History,
    pub(super) clock: Arc<ManualClock>,
    pub(super) bus: EventBus,
    _dir: Scratch,
    store: Store,
}

pub(super) fn lab(limits: HistoryLimits) -> Lab {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("hail-history-unit-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("unit.db")).unwrap();
    let clock = Arc::new(ManualClock::new());
    let bus = EventBus::new(64);
    let history = History::new(store.clone(), bus.clone(), clock.clone(), limits).unwrap();
    Lab {
        history,
        clock,
        bus,
        _dir: Scratch(dir),
        store,
    }
}

pub(super) fn at(lab: &Lab, back: Duration) -> SystemTime {
    lab.clock.wall() - back
}

pub(super) fn entry(call_id: u64, peer: &str, started: SystemTime) -> NewEntry {
    NewEntry {
        call_id,
        account: HistoryAccount::provisioned("https://hail.example", "main"),
        kind: HistoryKind::Answered,
        peer: peer.to_owned(),
        display_name: None,
        started,
        duration: Duration::from_secs(30),
        connected: true,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    }
}

fn record(direction: Direction, answered: bool, reason: EndReason) -> CallRecord {
    CallRecord {
        call: CallId::new(7),
        account: AccountRef::new(1),
        direction,
        peer: "sip:100@pbx.example".to_owned(),
        display_name: Some("Front desk".to_owned()),
        answered,
        reason,
        sip_status: None,
    }
}

fn timing(lab: &Lab) -> CallTiming {
    CallTiming {
        started: at(lab, Duration::from_secs(60)),
        connected: Some(at(lab, Duration::from_secs(45))),
        ended: lab.clock.wall(),
    }
}

pub(super) async fn next_event(events: &mut EventSubscription) -> Option<CoreEvent> {
    tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("no event arrived")
}

pub(super) async fn all(history: &History) -> Vec<crate::history::Entry> {
    history
        .page(HistoryQuery::first(200))
        .await
        .unwrap()
        .entries
}

#[tokio::test]
async fn answered_missed_and_outgoing_calls_are_recorded_with_their_kind() {
    let lab = lab(HistoryLimits::default());
    let account = HistoryAccount::manual("home");
    let calls = [
        (Direction::Incoming, true, EndReason::RemoteHangup),
        (Direction::Incoming, false, EndReason::RemoteHangup),
        (Direction::Incoming, false, EndReason::LocalReject),
        (Direction::Outgoing, true, EndReason::LocalHangup),
    ];
    for (index, (direction, answered, reason)) in calls.into_iter().enumerate() {
        let mut call = record(direction, answered, reason);
        call.call = CallId::new(index as u64 + 1);
        let mut when = timing(&lab);
        when.started += Duration::from_secs(index as u64);
        let new = NewEntry::from_call(&call, account.clone(), when);
        assert!(lab.history.record(new).await.unwrap());
    }
    let entries = all(&lab.history).await;
    let kinds: Vec<HistoryKind> = entries.iter().map(|entry| entry.kind).collect();
    assert_eq!(
        kinds,
        [
            HistoryKind::Outgoing,
            HistoryKind::Rejected,
            HistoryKind::Missed,
            HistoryKind::Answered
        ]
    );
    let answered = &entries[3];
    assert_eq!(answered.duration, Duration::from_secs(45));
    assert!(answered.connected);
    assert_eq!(answered.peer, "sip:100@pbx.example");
    assert_eq!(answered.display_name.as_deref(), Some("Front desk"));
    assert_eq!(answered.account, account);
    let missed = &entries[2];
    assert_eq!(missed.duration, Duration::ZERO);
    assert!(!missed.connected);
    assert_eq!(missed.reason, "remote_hangup");
}

#[tokio::test]
async fn a_repeated_end_of_the_same_call_is_recorded_once() {
    let lab = lab(HistoryLimits::default());
    let mut events = lab.bus.subscribe().unwrap();
    assert_eq!(next_event(&mut events).await, Some(CoreEvent::Started));
    let started = at(&lab, Duration::from_secs(60));
    assert!(lab.history.record(entry(5, "100", started)).await.unwrap());
    assert!(!lab.history.record(entry(5, "100", started)).await.unwrap());
    assert!(!lab.history.record(entry(5, "200", started)).await.unwrap());
    assert_eq!(all(&lab.history).await.len(), 1);
    assert_eq!(
        next_event(&mut events).await,
        Some(CoreEvent::HistoryChanged)
    );
    lab.bus.close();
    assert_eq!(next_event(&mut events).await, None);
}

#[tokio::test]
async fn a_new_call_reusing_an_old_call_id_after_a_restart_is_kept() {
    let lab = lab(HistoryLimits::default());
    let first = at(&lab, Duration::from_secs(3600));
    let second = at(&lab, Duration::from_secs(60));
    assert!(lab.history.record(entry(1, "100", first)).await.unwrap());
    assert!(lab.history.record(entry(1, "100", second)).await.unwrap());
    assert_eq!(all(&lab.history).await.len(), 2);
}

#[tokio::test]
async fn the_oldest_entries_go_when_the_count_limit_is_reached() {
    let lab = lab(HistoryLimits {
        max_entries: 3,
        max_age: Duration::from_secs(86_400),
    });
    for call in 1..=5u64 {
        let started = at(&lab, Duration::from_secs(600 - call * 10));
        lab.history
            .record(entry(call, &format!("10{call}"), started))
            .await
            .unwrap();
    }
    let peers: Vec<String> = all(&lab.history)
        .await
        .into_iter()
        .map(|entry| entry.peer)
        .collect();
    assert_eq!(peers, ["105", "104", "103"]);
}

#[tokio::test]
async fn entries_older_than_the_age_limit_go_on_the_next_record_and_on_the_first_page() {
    let lab = lab(HistoryLimits {
        max_entries: 100,
        max_age: Duration::from_secs(3600),
    });
    lab.history
        .record(entry(1, "old", at(&lab, Duration::from_secs(10))))
        .await
        .unwrap();
    lab.clock.advance(Duration::from_secs(3601));
    assert!(all(&lab.history).await.is_empty());
    lab.history
        .record(entry(2, "kept", at(&lab, Duration::from_secs(10))))
        .await
        .unwrap();
    lab.history
        .record(entry(3, "late", at(&lab, Duration::from_secs(7200))))
        .await
        .unwrap();
    let peers: Vec<String> = all(&lab.history)
        .await
        .into_iter()
        .map(|entry| entry.peer)
        .collect();
    assert_eq!(peers, ["kept"]);
}

#[tokio::test]
async fn pages_follow_the_cursor_without_gaps_or_repeats_across_equal_start_times() {
    let lab = lab(HistoryLimits::default());
    let tie = at(&lab, Duration::from_secs(100));
    for call in 1..=4u64 {
        lab.history
            .record(entry(call, &format!("tie-{call}"), tie))
            .await
            .unwrap();
    }
    for call in 5..=8u64 {
        let started = at(&lab, Duration::from_secs(100 - call));
        lab.history
            .record(entry(call, &format!("run-{call}"), started))
            .await
            .unwrap();
    }
    let mut seen = Vec::new();
    let mut after: Option<HistoryCursor> = None;
    for _ in 0..20 {
        let page = lab
            .history
            .page(HistoryQuery {
                search: None,
                limit: 3,
                after,
            })
            .await
            .unwrap();
        seen.extend(page.entries.into_iter().map(|entry| entry.peer));
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    assert!(seen.len() <= 8, "the paging does not end: {seen:?}");
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(seen.len(), 8);
    assert_eq!(unique.len(), 8);
    assert_eq!(&seen[..4], ["run-8", "run-7", "run-6", "run-5"]);
}

#[tokio::test]
async fn search_matches_numbers_and_names_without_case_and_treats_wildcards_literally() {
    let lab = lab(HistoryLimits::default());
    let mut named = entry(
        1,
        "sip:+4915112345@pbx.example",
        at(&lab, Duration::from_secs(30)),
    );
    named.display_name = Some("Анна Петрова".to_owned());
    lab.history.record(named).await.unwrap();
    let mut other = entry(2, "sip:200@pbx.example", at(&lab, Duration::from_secs(20)));
    other.display_name = Some("100% Sure_".to_owned());
    lab.history.record(other).await.unwrap();
    let find = |text: &'static str| {
        let history = lab.history.clone();
        async move {
            history
                .page(HistoryQuery {
                    search: Some(text.to_owned()),
                    limit: 10,
                    after: None,
                })
                .await
                .unwrap()
                .entries
                .len()
        }
    };
    assert_eq!(find("15112").await, 1);
    assert_eq!(find("анна").await, 1);
    assert_eq!(find("ПЕТРОВА").await, 1);
    assert_eq!(find("100%").await, 1);
    assert_eq!(find("e_").await, 1);
    assert_eq!(find("%").await, 1);
    assert_eq!(find("_").await, 1);
    assert_eq!(find("sip:").await, 2);
    assert_eq!(find("nobody").await, 0);
    assert_eq!(find("   ").await, 2);
}

#[tokio::test]
async fn invalid_page_sizes_and_search_texts_are_refused() {
    let lab = lab(HistoryLimits::default());
    for limit in [0, 201] {
        let error = lab
            .history
            .page(HistoryQuery::first(limit))
            .await
            .unwrap_err();
        assert!(matches!(error, HistoryError::InvalidPageSize));
    }
    for search in ["a\u{7}".to_owned(), "x".repeat(65)] {
        let query = HistoryQuery {
            search: Some(search),
            limit: 5,
            after: None,
        };
        let error = lab.history.page(query).await.unwrap_err();
        assert!(matches!(error, HistoryError::InvalidSearch));
    }
    let zero = HistoryLimits {
        max_entries: 0,
        max_age: Duration::from_secs(1),
    };
    let rejected = History::new(lab.store.clone(), lab.bus.clone(), lab.clock.clone(), zero);
    assert!(matches!(rejected, Err(HistoryError::InvalidLimits)));
}

#[tokio::test]
async fn one_entry_can_be_deleted_and_the_whole_history_cleared() {
    let lab = lab(HistoryLimits::default());
    for call in 1..=3u64 {
        let started = at(&lab, Duration::from_secs(100 - call));
        lab.history
            .record(entry(call, "100", started))
            .await
            .unwrap();
    }
    let entries = all(&lab.history).await;
    assert!(lab.history.delete(entries[0].id).await.unwrap());
    assert!(!lab.history.delete(entries[0].id).await.unwrap());
    assert_eq!(all(&lab.history).await.len(), 2);
    assert_eq!(lab.history.clear().await.unwrap(), 2);
    assert!(all(&lab.history).await.is_empty());
}

#[tokio::test]
async fn text_from_the_wire_is_cleaned_before_it_is_stored() {
    let lab = lab(HistoryLimits::default());
    let mut dirty = entry(1, "sip:1\r\n00@x", at(&lab, Duration::from_secs(5)));
    dirty.display_name = Some("\u{7}\n".to_owned());
    lab.history.record(dirty).await.unwrap();
    let stored = &all(&lab.history).await[0];
    assert_eq!(stored.peer, "sip:100@x");
    assert_eq!(stored.display_name, None);
}
