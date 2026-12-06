mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_core::provisioning::{ENGINE_REMOVE_TIMEOUT, LineState, ProvisioningStatus};
use provisioning_support::{
    Lab, RETRY_MAX, RETRY_MIN, Scripted, account, eventually, lock, profile,
};
use serde_json::{Value, json};

const FIRST: &str = "pbx-first-4c1d97";
const SECOND: &str = "pbx-second-82ab03";

async fn running(accounts: Vec<Value>) -> Lab {
    let lab = Lab::start(profile(accounts), &[("first", FIRST), ("second", SECOND)]).await;
    lab.stream_open(1).await;
    eventually("the sync after the stream opened", || {
        (lock(&lab.server.fake.if_none_match).len() >= 2).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    lab
}

fn count(lab: &Lab, entry: &str) -> usize {
    lab.log().iter().filter(|line| *line == entry).count()
}

fn state(lab: &Lab, id: &str) -> LineState {
    lab.snapshot()
        .accounts
        .into_iter()
        .find(|account| account.id.as_deref() == Some(id))
        .map(|account| account.state)
        .unwrap()
}

fn script(lab: &Lab, status: u16, code: &'static str, retry_after: Option<u64>) {
    lock(&lab.server.fake.scripted).push(Scripted {
        account: "second".to_owned(),
        status,
        code,
        retry_after,
    });
}

async fn add_second(lab: &Lab) {
    *lock(&lab.server.fake.profile) = profile(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ]);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Online);
    assert_eq!(state(lab, "second"), LineState::NoCredentials);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_left_without_its_password_is_retried_before_the_next_poll() {
    let lab = running(vec![account("first", "pbx.example")]).await;
    lab.active(&["first"]).await;
    script(&lab, 503, "unavailable", None);
    add_second(&lab).await;
    lab.timer.advance(RETRY_MAX);
    lab.active(&["first", "second"]).await;
    assert_eq!(count(&lab, "credentials second"), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_retry_waits_for_the_retry_after_of_a_busy_server() {
    let lab = running(vec![account("first", "pbx.example")]).await;
    lab.active(&["first"]).await;
    script(&lab, 429, "rate_limited", Some(5));
    add_second(&lab).await;
    lab.timer.advance(Duration::from_secs(4));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(count(&lab, "credentials second"), 1);
    lab.timer.advance(Duration::from_secs(1));
    lab.active(&["first", "second"]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_failure_is_retried_with_the_stored_password() {
    let lab = Lab::start(
        profile(vec![
            account("first", "pbx.example"),
            account("second", "pbx.example"),
        ]),
        &[("first", FIRST), ("second", SECOND)],
    )
    .await;
    lock(&lab.engine.refusing).insert("second".to_owned());
    lab.active(&["first"]).await;
    lab.settled("the refused line", |snapshot| {
        snapshot
            .accounts
            .iter()
            .any(|account| matches!(account.state, LineState::Failed(_)))
    })
    .await;
    eventually("a second attempt", || {
        (count(&lab, "apply second") >= 2).then_some(())
    })
    .await;
    lock(&lab.engine.refusing).clear();
    for _ in 0..4 {
        lab.timer.advance(RETRY_MAX);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    lab.active(&["first", "second"]).await;
    assert_eq!(lab.engine.password("second").as_deref(), Some(SECOND));
    assert_eq!(count(&lab, "credentials second"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_error_that_is_no_refusal_keeps_the_line_and_its_password() {
    let lab = running(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ])
    .await;
    lab.active(&["first", "second"]).await;
    let mut renamed = account("second", "pbx.example");
    renamed["display_name"] = json!("Front desk");
    *lock(&lab.server.fake.profile) = profile(vec![account("first", "pbx.example"), renamed]);
    script(&lab, 408, "body_timeout", None);
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);
    assert_eq!(lab.engine.password("second").as_deref(), Some(SECOND));
    assert_eq!(lab.password("second").as_deref(), Some(SECOND));
    assert_eq!(state(&lab, "second"), LineState::Active);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_change_applies_the_lines_with_their_stored_passwords() {
    let lab = running(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ])
    .await;
    lab.active(&["first", "second"]).await;
    let calls = lab.log().len();
    lock(&lab.server.fake.profile)["policy"]["srtp_required"] = json!(true);
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.log()[calls..], ["apply first", "apply second"]);
    let applied = lock(&lab.engine.lines)["second"].clone();
    assert_eq!(applied.line.policy.srtp_required, Some(true));
    assert_eq!(applied.password.as_str(), SECOND);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_401_after_a_refresh_gives_up_without_another_refresh() {
    let lab = running(vec![account("first", "pbx.example")]).await;
    lab.active(&["first"]).await;
    let before = lab.server.fake.generation.load(Ordering::SeqCst);
    lab.server.fake.rejecting.store(true, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    assert_eq!(
        lab.server.fake.generation.load(Ordering::SeqCst),
        before + 1
    );
    assert_eq!(lab.engine.keys(), vec!["first"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_profile_fetch_waits_for_the_retry_after_of_the_server() {
    let lab = running(vec![account("first", "pbx.example")]).await;
    lab.active(&["first"]).await;
    let fake = &lab.server.fake;
    fake.retry_after.store(5, Ordering::SeqCst);
    fake.failing.store(true, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    let asked = fake.profile_requests.load(Ordering::SeqCst);
    lab.timer.advance(Duration::from_secs(4));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(fake.profile_requests.load(Ordering::SeqCst), asked);
    lab.timer.advance(Duration::from_secs(1));
    eventually("the profile asked again", || {
        (fake.profile_requests.load(Ordering::SeqCst) > asked).then_some(())
    })
    .await;
}

async fn profile_fails(lab: &Lab, retry_after: u64) -> usize {
    let fake = &lab.server.fake;
    fake.retry_after.store(retry_after, Ordering::SeqCst);
    fake.failing.store(true, Ordering::SeqCst);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    fake.profile_requests.load(Ordering::SeqCst)
}

async fn asked_again(lab: &Lab, asked: usize) {
    eventually("the profile asked again", || {
        (lab.server.fake.profile_requests.load(Ordering::SeqCst) > asked).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_profile_fetch_backs_off_before_asking_again() {
    let lab = running(vec![account("first", "pbx.example")]).await;
    let asked = profile_fails(&lab, 0).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        lab.server.fake.profile_requests.load(Ordering::SeqCst),
        asked
    );
    lab.timer.advance(RETRY_MIN);
    asked_again(&lab, asked).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retry_after_beyond_the_longest_delay_waits_only_the_longest_delay() {
    let lab = running(vec![account("first", "pbx.example")]).await;
    let asked = profile_fails(&lab, 86_400).await;
    lab.timer.advance(RETRY_MAX);
    asked_again(&lab, asked).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_the_engine_did_not_remove_is_removed_again_before_the_next_poll() {
    let lab = running(vec![
        account("first", "pbx.example"),
        account("second", "pbx.example"),
    ])
    .await;
    lab.active(&["first", "second"]).await;
    lock(&lab.engine.stuck).insert("second".to_owned());
    *lock(&lab.server.fake.profile) = profile(vec![account("first", "pbx.example")]);
    let unstick = async {
        eventually("the removal started", || {
            (count(&lab, "remove second") == 1).then_some(())
        })
        .await;
        lab.timer.advance(ENGINE_REMOVE_TIMEOUT);
    };
    let (synced, ()) = tokio::join!(lab.provisioning().sync_now(), unstick);
    synced.unwrap();
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);
    lock(&lab.engine.stuck).clear();
    lab.timer.advance(RETRY_MAX);
    lab.active(&["first"]).await;
    assert_eq!(count(&lab, "remove second"), 2);
}
