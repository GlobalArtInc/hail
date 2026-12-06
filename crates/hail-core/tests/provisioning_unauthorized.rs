mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;

use hail_core::provisioning::ProvisioningStatus;
use provisioning_support::{Lab, account, eventually, lock, profile};

async fn rejected_syncs(lab: &Lab, count: usize) {
    lab.server.fake.rejecting.store(true, Ordering::SeqCst);
    for _ in 0..count {
        let snapshot = lab.provisioning().sync_now().await.unwrap();
        assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_token_rejected_again_is_refreshed_once_until_an_answer_arrives() {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", "pbx-first-4c1d97")],
    )
    .await;
    lab.stream_open(1).await;
    eventually("the sync after the stream opened", || {
        (lock(&lab.server.fake.if_none_match).len() >= 2).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    lab.active(&["first"]).await;
    let fake = &lab.server.fake;
    let refreshes = fake.generation.load(Ordering::SeqCst);

    rejected_syncs(&lab, 3).await;
    assert_eq!(fake.generation.load(Ordering::SeqCst), refreshes + 1);
    assert!(lab.snapshot().events_connected);

    fake.rejecting.store(false, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Online);

    rejected_syncs(&lab, 3).await;
    assert_eq!(fake.generation.load(Ordering::SeqCst), refreshes + 2);
}
