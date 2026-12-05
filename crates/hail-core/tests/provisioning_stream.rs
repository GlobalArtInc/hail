mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_core::provisioning::ProvisioningConfig;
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

async fn reconnect(lab: &Lab, count: usize) {
    let delay = eventually("a backoff sleep", || backoff_sleep(lab)).await;
    lab.timer.advance(delay);
    lab.stream_open(count).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resync_event_fetches_the_profile_again() {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[
            ("first", "pbx-first-4c1d97"),
            ("second", "pbx-second-82ab03"),
        ],
    )
    .await;
    lab.active(&["first"]).await;
    lab.stream_open(1).await;
    eventually("the sync after the stream opened", || {
        (lock(&lab.server.fake.if_none_match).len() >= 2).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    *lock(&lab.server.fake.profile) = profile(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ]);
    lab.server.push(Push::Event(json!({
        "id": "7",
        "type": "resync",
        "time": "2026-12-05T10:00:00Z"
    })));
    lab.active(&["first", "second"]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_handshake_waits_for_its_retry_after() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.server
        .fake
        .events_retry_after
        .store(5, Ordering::SeqCst);
    lab.server.fake.events_status.store(429, Ordering::SeqCst);
    eventually("a refused attempt", || (attempts(&lab) == 1).then_some(())).await;
    let delay = eventually("a backoff sleep", || backoff_sleep(&lab)).await;
    assert_eq!(delay, Duration::from_secs(5));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_stream_is_closed_after_the_idle_timeout() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    let idle = ProvisioningConfig::DEFAULT_STREAM_IDLE_TIMEOUT;
    eventually("the idle timer", || {
        lab.timer.pending().contains(&idle).then_some(())
    })
    .await;
    lab.timer.advance(idle);
    lab.settled("the stream closed", |snapshot| !snapshot.events_connected)
        .await;
    reconnect(&lab, 2).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_for_an_expired_token_reconnects_with_a_fresh_one() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    lab.server.push(Push::Close(4001));
    lab.settled("the stream closed", |snapshot| !snapshot.events_connected)
        .await;
    reconnect(&lab, 2).await;
    let tokens = lock(&lab.server.fake.stream_tokens).clone();
    assert_ne!(tokens[0], tokens[1]);
}
