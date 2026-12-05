mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use provisioning_support::{
    FALLBACK_POLL, Lab, Push, RETRY_MAX, RETRY_MIN, account, eventually, lock, profile,
};
use serde_json::json;

fn backoff_sleep(lab: &Lab) -> Option<Duration> {
    lab.timer
        .pending()
        .into_iter()
        .find(|left| *left <= RETRY_MAX)
}

fn attempts(lab: &Lab) -> usize {
    lock(&lab.server.fake.stream_queries).len()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconnects_wait_longer_after_each_failure_with_jitter() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.server.fake.events_status.store(503, Ordering::SeqCst);
    let mut ceiling = RETRY_MIN;
    for attempt in 1..=6 {
        eventually("a reconnect attempt", || {
            (attempts(&lab) == attempt).then_some(())
        })
        .await;
        let delay = eventually("a backoff sleep", || backoff_sleep(&lab)).await;
        assert!(
            delay >= ceiling / 2 && delay <= ceiling,
            "attempt {attempt}: {delay:?} outside {ceiling:?}"
        );
        lab.timer
            .advance(delay.saturating_sub(Duration::from_millis(1)));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            attempts(&lab),
            attempt,
            "reconnected before the delay ran out"
        );
        lab.timer.advance(Duration::from_millis(1));
        ceiling = (ceiling * 2).min(RETRY_MAX);
    }
    assert!(FALLBACK_POLL > RETRY_MAX);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconnect_resumes_after_the_last_event_received() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    for (id, kind) in [("41", "directory_changed"), ("42", "call_log_changed")] {
        lab.server.push(Push::Event(json!({
            "id": id,
            "type": kind,
            "time": "2026-12-05T10:00:00Z"
        })));
    }
    lab.server.push(Push::Event(
        json!({ "id": "43", "type": "profile_changed" }),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    lab.server.push(Push::Drop);
    let delay = eventually("a backoff sleep", || backoff_sleep(&lab)).await;
    lab.timer.advance(delay);
    lab.stream_open(2).await;
    let queries = lock(&lab.server.fake.stream_queries).clone();
    assert_eq!(queries, vec![None, Some("42".to_owned())]);
}
