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
    let lab = Lab::start_with(
        profile(vec![account("first", "pbx.example")]),
        &[],
        |server| {
            server.fake.events_status.store(503, Ordering::SeqCst);
        },
    )
    .await;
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

async fn busy_handshake_delay(retry_after: u64) -> Duration {
    let lab = Lab::start_with(
        profile(vec![account("first", "pbx.example")]),
        &[],
        |server| {
            server.fake.retry_after.store(retry_after, Ordering::SeqCst);
            server.fake.events_status.store(429, Ordering::SeqCst);
        },
    )
    .await;
    eventually("a refused attempt", || (attempts(&lab) == 1).then_some(())).await;
    eventually("a backoff sleep", || backoff_sleep(&lab)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_handshake_waits_for_its_retry_after() {
    assert_eq!(busy_handshake_delay(5).await, Duration::from_secs(5));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_handshake_waits_no_longer_than_the_longest_delay() {
    assert_eq!(busy_handshake_delay(86_400).await, RETRY_MAX);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_handshake_rejected_again_after_a_refresh_waits_without_refreshing() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    eventually("the sync after the stream opened", || {
        (lock(&lab.server.fake.if_none_match).len() >= 2).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    let fake = &lab.server.fake;
    let refreshes = fake.generation.load(Ordering::SeqCst);
    let handshakes = fake.handshakes.load(Ordering::SeqCst);
    fake.rejecting.store(true, Ordering::SeqCst);
    lab.server.push(Push::Drop);
    for round in 1..=3 {
        let delay = eventually("a backoff sleep", || backoff_sleep(&lab)).await;
        lab.timer.advance(delay);
        eventually("a rejected handshake", || {
            (fake.handshakes.load(Ordering::SeqCst) >= handshakes + round).then_some(())
        })
        .await;
    }
    let delay = eventually("a backoff sleep", || backoff_sleep(&lab)).await;
    assert_eq!(fake.generation.load(Ordering::SeqCst), refreshes + 1);
    fake.rejecting.store(false, Ordering::SeqCst);
    lab.timer.advance(delay);
    lab.stream_open(2).await;
}

async fn rejected_series(lab: &Lab, rounds: usize) {
    let fake = &lab.server.fake;
    let handshakes = fake.handshakes.load(Ordering::SeqCst);
    fake.rejecting.store(true, Ordering::SeqCst);
    lab.server.push(Push::Drop);
    for round in 1..=rounds {
        let delay = eventually("a backoff sleep", || backoff_sleep(lab)).await;
        lab.timer.advance(delay);
        eventually("a rejected handshake", || {
            (fake.handshakes.load(Ordering::SeqCst) >= handshakes + round).then_some(())
        })
        .await;
    }
    eventually("a backoff sleep", || backoff_sleep(lab)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_between_two_rejected_handshakes_allows_a_new_refresh() {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", "pbx-first-4c1d97")],
    )
    .await;
    lab.active(&["first"]).await;
    lab.stream_open(1).await;
    let fake = &lab.server.fake;
    let syncs = lock(&fake.if_none_match).len();
    lab.server.push(Push::Event(json!({
        "id": "5",
        "type": "profile_changed",
        "time": "2026-12-05T10:00:00Z"
    })));
    eventually("the sync after the event", || {
        (lock(&fake.if_none_match).len() > syncs).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    let refreshes = fake.generation.load(Ordering::SeqCst);

    rejected_series(&lab, 2).await;
    assert_eq!(fake.generation.load(Ordering::SeqCst), refreshes + 1);
    fake.rejecting.store(false, Ordering::SeqCst);
    reconnect(&lab, 2).await;

    rejected_series(&lab, 2).await;
    assert_eq!(fake.generation.load(Ordering::SeqCst), refreshes + 2);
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
