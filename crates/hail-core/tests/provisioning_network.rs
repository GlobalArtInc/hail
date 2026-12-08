mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_core::provisioning::ProvisioningStatus;
use provisioning_support::{Lab, Push, RETRY_MIN, account, eventually, lock, profile};
use serde_json::json;

const SETTLE: Duration = Duration::from_millis(300);

fn profile_requests(lab: &Lab) -> usize {
    lab.server.fake.profile_requests.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_network_change_syncs_and_reopens_the_stream_once() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    eventually("the sync that follows the first stream connection", || {
        (profile_requests(&lab) >= 2).then_some(())
    })
    .await;
    lab.server.push(Push::Event(json!({
        "id": "41",
        "type": "directory_changed",
        "time": "2026-12-05T10:00:00Z"
    })));
    tokio::time::sleep(SETTLE).await;
    let requests = profile_requests(&lab);
    lab.provisioning().network_changed();
    eventually("a sync after the network change", || {
        (profile_requests(&lab) > requests).then_some(())
    })
    .await;
    lab.stream_open(2).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(profile_requests(&lab), requests + 1);
    let queries = lock(&lab.server.fake.stream_queries).clone();
    assert_eq!(queries, vec![None, Some("41".to_owned())]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_network_change_retries_a_failed_sync_without_waiting_for_the_backoff() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    eventually("the sync that follows the first stream connection", || {
        (profile_requests(&lab) >= 2).then_some(())
    })
    .await;
    lab.server.fake.failing.store(true, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    lab.server.fake.failing.store(false, Ordering::SeqCst);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(lab.snapshot().status, ProvisioningStatus::Offline);
    lab.provisioning().network_changed();
    lab.settled("the profile is fetched again", |snapshot| {
        snapshot.status == ProvisioningStatus::Online
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_successful_sync_starts_the_pauses_again() {
    let lab = Lab::start(profile(vec![account("first", "pbx.example")]), &[]).await;
    lab.stream_open(1).await;
    lab.server.push(Push::Event(json!({
        "id": "41",
        "type": "directory_changed",
        "time": "2026-12-05T10:00:00Z"
    })));
    tokio::time::sleep(SETTLE).await;
    lab.server.fake.failing.store(true, Ordering::SeqCst);
    for _ in 0..3 {
        lab.provisioning().sync_now().await.unwrap();
    }
    lab.server.fake.failing.store(false, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Online);
    lab.server.fake.failing.store(true, Ordering::SeqCst);
    lab.provisioning().sync_now().await.unwrap();
    let requests = profile_requests(&lab);
    lab.timer.advance(RETRY_MIN);
    eventually("a retry after the shortest pause", || {
        (profile_requests(&lab) > requests).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_network_change_cuts_the_stream_reconnect_pause_short() {
    let lab = Lab::start_with(
        profile(vec![account("first", "pbx.example")]),
        &[],
        |server| {
            server.fake.events_status.store(503, Ordering::SeqCst);
        },
    )
    .await;
    eventually("a refused stream", || {
        (!lock(&lab.server.fake.stream_queries).is_empty()).then_some(())
    })
    .await;
    tokio::time::sleep(SETTLE).await;
    lab.server.fake.events_status.store(0, Ordering::SeqCst);
    lab.provisioning().network_changed();
    lab.stream_open(1).await;
}
