use hail_core::CoreEvent;
use hail_core::history::{HistoryAccount, HistoryQuery};
use serde_json::Value;
use tokio::sync::oneshot;

use super::Subscription;
use super::history::HISTORY_SEEN_SETTING;
use super::session_end_tests::record;
use super::tests::{Harness, WAIT};
use crate::request::AccountRef;
use crate::wire::{HistoryWire, Message, Slice};

fn subscribe(harness: &mut Harness) -> Subscription {
    let (reply, mut answer) = oneshot::channel();
    harness.actor.subscribe(reply);
    answer.try_recv().unwrap()
}

async fn next(subscription: &mut Subscription) -> Message {
    tokio::time::timeout(WAIT, subscription.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recorded_call_reaches_the_stream_as_a_history_slice() {
    let mut harness = Harness::start().await;
    let mut stream = subscribe(&mut harness);
    assert!(matches!(next(&mut stream).await, Message::Snapshot { .. }));
    record(&harness, 7, HistoryAccount::manual("home")).await;
    loop {
        let event = tokio::time::timeout(WAIT, harness.actor.core_events.recv())
            .await
            .unwrap();
        let history = event == Some(CoreEvent::HistoryChanged);
        harness.actor.core_event(event);
        if history {
            break;
        }
    }
    let message = next(&mut stream).await;
    let Message::Slice { slice, .. } = message else {
        panic!("expected a slice, got {message:?}");
    };
    assert_eq!(
        *slice,
        Slice::History(HistoryWire {
            rev: 1,
            seen_until_ms: 0
        })
    );
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_core_events_count_as_a_history_change() {
    let mut harness = Harness::start().await;
    let mut stream = subscribe(&mut harness);
    next(&mut stream).await;
    harness
        .actor
        .core_event(Some(CoreEvent::EventsSkipped { count: 2 }));
    let Message::Snapshot { state, .. } = next(&mut stream).await else {
        panic!("expected a snapshot");
    };
    assert_eq!(state.history.rev, 1);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_seen_mark_never_moves_back() {
    let mut harness = Harness::start().await;
    let settings = harness.actor.core.settings();
    let ahead = i64::MAX / 2;
    settings.set(HISTORY_SEEN_SETTING, ahead).await.unwrap();
    harness.actor.history_marks.load(&settings).await;
    let (reply, answer) = oneshot::channel();
    harness.actor.history_mark_seen(reply);
    assert_eq!(harness.drive(answer).await, Ok(Value::Null));
    assert_eq!(
        harness.actor.history_marks.wire().seen_until_ms,
        u64::try_from(ahead).unwrap()
    );
    assert_eq!(
        settings.get_int(HISTORY_SEEN_SETTING).await.unwrap(),
        Some(ahead)
    );
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_or_clear_publishes_the_change_before_it_resolves() {
    let mut harness = Harness::start().await;
    record(&harness, 1, HistoryAccount::manual("home")).await;
    record(&harness, 2, HistoryAccount::manual("home")).await;
    let mut stream = subscribe(&mut harness);
    next(&mut stream).await;
    let first = harness
        .actor
        .core
        .history()
        .page(HistoryQuery::first(1))
        .await
        .unwrap();
    let id = first.entries[0].id.get().to_string();

    let (reply, answer) = oneshot::channel();
    harness.actor.history_delete(AccountRef { id }, reply);
    assert_eq!(harness.drive(answer).await, Ok(Value::Null));
    let (reply, answer) = oneshot::channel();
    harness.actor.history_clear(reply);
    assert_eq!(harness.drive(answer).await, Ok(Value::Null));

    let mut revs = Vec::new();
    while let Ok(Some(message)) =
        tokio::time::timeout(std::time::Duration::from_millis(200), stream.recv()).await
    {
        if let Message::Slice { slice, .. } = message
            && let Slice::History(history) = *slice
        {
            revs.push(history.rev);
        }
    }
    assert_eq!(revs, vec![1, 2]);
    harness.stop().await;
}
