mod common;
mod provisioning_support;

use hail_core::provisioning::LineState;
use provisioning_support::{Lab, RETRY_MAX, Scripted, account, eventually, lock, profile};

const FIRST: &str = "pbx-first-4c1d97";
const SECOND: &str = "pbx-second-82ab03";
const RENEWED: &str = "pbx-second-renewed-5e07aa";

async fn running() -> Lab {
    let lab = Lab::start(
        profile(vec![
            account("first", "pbx.example"),
            account("second", "pbx.example"),
        ]),
        &[("first", FIRST), ("second", SECOND)],
    )
    .await;
    lab.stream_open(1).await;
    eventually("the sync after the stream opened", || {
        (lock(&lab.server.fake.if_none_match).len() >= 2).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    lab.active(&["first", "second"]).await;
    lab
}

fn count(lab: &Lab, entry: &str) -> usize {
    lab.log().iter().filter(|line| *line == entry).count()
}

async fn move_while_credentials_fail(lab: &Lab, failures: usize) {
    for _ in 0..failures {
        lock(&lab.server.fake.scripted).push(Scripted {
            account: "second".to_owned(),
            status: 503,
            code: "unavailable",
            retry_after: None,
        });
    }
    lock(&lab.server.fake.passwords).insert("second".to_owned(), RENEWED.to_owned());
    *lock(&lab.server.fake.profile) = profile(vec![
        account("first", "pbx.example"),
        account("second", "moved.example"),
    ]);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert!(!snapshot.problems.is_empty());
    assert_eq!(lab.engine.password("second").as_deref(), Some(SECOND));
    assert_eq!(count(lab, "credentials second"), 2);
}

async fn line_retry_scheduled(lab: &Lab) {
    eventually("a line retry", || {
        lab.timer
            .pending()
            .iter()
            .any(|left| *left <= RETRY_MAX)
            .then_some(())
    })
    .await;
}

async fn renewed(lab: &Lab) {
    eventually("the renewed password", || {
        (lab.engine.password("second").as_deref() == Some(RENEWED)).then_some(())
    })
    .await;
    assert_eq!(lab.password("second").as_deref(), Some(RENEWED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_account_on_its_earlier_password_asks_again_until_a_new_one_arrives() {
    let lab = running().await;
    move_while_credentials_fail(&lab, 2).await;
    let applies = count(&lab, "apply second");
    lab.timer.advance(RETRY_MAX);
    eventually("a repeated request", || {
        (count(&lab, "credentials second") == 3).then_some(())
    })
    .await;
    line_retry_scheduled(&lab).await;
    lab.timer.advance(RETRY_MAX);
    renewed(&lab).await;
    assert_eq!(count(&lab, "credentials second"), 4);
    assert_eq!(count(&lab, "apply second"), applies + 1);
    lab.settled("the renewed line", |snapshot| {
        snapshot.problems.is_empty()
            && snapshot
                .accounts
                .iter()
                .all(|account| account.state == LineState::Active)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_account_on_its_earlier_password_asks_again_after_a_restart() {
    let mut lab = running().await;
    move_while_credentials_fail(&lab, 1).await;
    lab.halt().await;
    lab.launch();
    renewed(&lab).await;
    assert_eq!(count(&lab, "credentials second"), 3);
    assert_eq!(count(&lab, "credentials first"), 1);
}
