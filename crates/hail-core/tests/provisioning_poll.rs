mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use provisioning_support::{FALLBACK_POLL, Lab, POLL, Push, account, eventually, lock, profile};

const FIRST: &str = "pbx-first-4c1d97";

fn requests(lab: &Lab) -> usize {
    lab.server.fake.profile_requests.load(Ordering::SeqCst)
}

async fn streaming(idle: Duration) -> Lab {
    let lab = Lab::start_idle(
        profile(vec![account("first", "pbx.example")]),
        &[("first", FIRST)],
        idle,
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

async fn polled_after(lab: &Lab, interval: Duration) {
    let before = requests(lab);
    lab.timer.advance(interval - Duration::from_secs(1));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(requests(lab), before, "polled before {interval:?}");
    lab.timer.advance(Duration::from_secs(1));
    eventually("a poll", || (requests(lab) > before).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_stream_polls_the_profile_at_the_long_interval() {
    let lab = streaming(POLL * 2).await;
    polled_after(&lab, POLL).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_stream_brings_the_next_poll_forward_to_the_fallback_interval() {
    let lab = streaming(POLL * 2).await;
    lab.server.fake.events_status.store(503, Ordering::SeqCst);
    lab.server.push(Push::Drop);
    eventually("the fallback poll", || {
        lab.timer.pending().contains(&FALLBACK_POLL).then_some(())
    })
    .await;
    polled_after(&lab, FALLBACK_POLL).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_poll_while_the_stream_stays_closed_schedules_the_next_one_at_the_fallback_interval() {
    let lab = streaming(POLL * 2).await;
    lab.server.fake.events_status.store(503, Ordering::SeqCst);
    lab.server.push(Push::Drop);
    eventually("the fallback poll", || {
        lab.timer.pending().contains(&FALLBACK_POLL).then_some(())
    })
    .await;
    polled_after(&lab, FALLBACK_POLL).await;
    eventually("the next fallback poll", || {
        lab.timer.pending().contains(&FALLBACK_POLL).then_some(())
    })
    .await;
    assert!(!lab.timer.pending().contains(&POLL));
    polled_after(&lab, FALLBACK_POLL).await;
}
