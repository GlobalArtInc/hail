mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_core::provisioning::ProvisioningStatus;
use provisioning_support::{Lab, Push, RETRY_MAX, Scripted, account, eventually, lock, profile};

async fn rejected_syncs(lab: &Lab, count: usize) {
    lab.server.fake.rejecting.store(true, Ordering::SeqCst);
    for _ in 0..count {
        let snapshot = lab.provisioning().sync_now().await.unwrap();
        assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    }
}

async fn settled() -> Lab {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[
            ("first", "pbx-first-4c1d97"),
            ("second", "pbx-second-82ab03"),
        ],
    )
    .await;
    lab.stream_open(1).await;
    eventually("the sync after the stream opened", || {
        (lock(&lab.server.fake.if_none_match).len() >= 2).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    lab.active(&["first"]).await;
    lab
}

fn refreshes(lab: &Lab) -> usize {
    lab.server.fake.generation.load(Ordering::SeqCst)
}

fn rejected_on(lab: &Lab, endpoint: &str) -> usize {
    lock(&lab.server.fake.rejected)
        .iter()
        .filter(|seen| **seen == endpoint)
        .count()
}

fn backoff_sleep(lab: &Lab) -> Option<Duration> {
    lab.timer
        .pending()
        .into_iter()
        .find(|left| *left <= RETRY_MAX)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_token_rejected_again_is_refreshed_once_until_an_answer_arrives() {
    let lab = settled().await;
    let before = refreshes(&lab);

    rejected_syncs(&lab, 3).await;
    assert_eq!(refreshes(&lab), before + 1);
    assert!(lab.snapshot().events_connected);

    lab.server.fake.rejecting.store(false, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Online);

    rejected_syncs(&lab, 3).await;
    assert_eq!(refreshes(&lab), before + 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn credentials_rejected_on_every_round_are_refreshed_once_while_the_profile_answers() {
    let lab = settled().await;
    let before = refreshes(&lab);
    lock(&lab.server.fake.rejecting_on).insert("credentials");
    *lock(&lab.server.fake.profile) = profile(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ]);
    for _ in 0..3 {
        let snapshot = lab.provisioning().sync_now().await.unwrap();
        assert_eq!(snapshot.status, ProvisioningStatus::Online);
    }
    assert_eq!(rejected_on(&lab, "credentials"), 4);
    assert_eq!(refreshes(&lab), before + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_rejected_on_every_handshake_is_refreshed_once_while_the_api_answers() {
    let lab = settled().await;
    let before = refreshes(&lab);
    lock(&lab.server.fake.rejecting_on).insert("events");
    lab.server.push(Push::Drop);
    for round in 1..=3 {
        let delay = eventually("a backoff sleep", || backoff_sleep(&lab)).await;
        let snapshot = lab.provisioning().sync_now().await.unwrap();
        assert_eq!(snapshot.status, ProvisioningStatus::Online);
        lab.timer.advance(delay);
        eventually("a rejected handshake", || {
            (rejected_on(&lab, "events") >= round).then_some(())
        })
        .await;
    }
    eventually("a backoff sleep", || backoff_sleep(&lab)).await;
    assert_eq!(rejected_on(&lab, "events"), 3);
    assert_eq!(refreshes(&lab), before + 1);
}

fn add_second(lab: &Lab) {
    *lock(&lab.server.fake.profile) = profile(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ]);
}

async fn advancing_until(lab: &Lab, what: &str, done: impl Fn() -> bool) {
    eventually(what, || {
        if done() {
            return Some(());
        }
        if let Some(delay) = backoff_sleep(lab) {
            lab.timer.advance(delay);
        }
        None
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn credentials_rejected_during_a_stream_series_keep_it_open_after_the_stream_connects() {
    let lab = settled().await;
    let before = refreshes(&lab);
    lock(&lab.server.fake.rejecting_on).extend(["events", "credentials"]);
    lab.server.push(Push::Drop);
    advancing_until(&lab, "a refresh after a rejected handshake", || {
        refreshes(&lab) == before + 1
    })
    .await;
    add_second(&lab);
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(rejected_on(&lab, "credentials"), 1);
    lock(&lab.server.fake.rejecting_on).remove("events");
    advancing_until(&lab, "a connected stream", || {
        lock(&lab.server.fake.stream_tokens).len() == 2 && lab.snapshot().events_connected
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    assert!(rejected_on(&lab, "credentials") >= 2);
    assert_eq!(refreshes(&lab), before + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_rejected_during_a_credentials_series_keeps_it_open_after_they_answer() {
    let lab = settled().await;
    let before = refreshes(&lab);
    lock(&lab.server.fake.rejecting_on).extend(["events", "credentials"]);
    add_second(&lab);
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(rejected_on(&lab, "credentials"), 2);
    assert_eq!(refreshes(&lab), before + 1);
    lab.server.push(Push::Drop);
    advancing_until(&lab, "a rejected handshake", || {
        rejected_on(&lab, "events") == 1
    })
    .await;
    lock(&lab.server.fake.rejecting_on).remove("credentials");
    lab.provisioning().sync_now().await.unwrap();
    lab.active(&["first", "second"]).await;
    advancing_until(&lab, "another rejected handshake", || {
        rejected_on(&lab, "events") == 3
    })
    .await;
    assert_eq!(refreshes(&lab), before + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failure_that_does_not_show_the_token_was_accepted_keeps_the_series_open() {
    let lab = settled().await;
    let before = refreshes(&lab);
    lock(&lab.server.fake.rejecting_on).insert("credentials");
    add_second(&lab);
    lab.provisioning().sync_now().await.unwrap();
    lock(&lab.server.fake.rejecting_on).remove("credentials");
    lock(&lab.server.fake.scripted).push(Scripted {
        account: "second".to_owned(),
        status: 503,
        code: "unavailable",
        retry_after: None,
    });
    lab.provisioning().sync_now().await.unwrap();
    assert!(lab.log().contains(&"credentials second".to_owned()));
    lock(&lab.server.fake.rejecting_on).insert("credentials");
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(rejected_on(&lab, "credentials"), 3);
    assert_eq!(refreshes(&lab), before + 1);
}
