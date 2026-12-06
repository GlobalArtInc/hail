mod common;
mod provisioning_support;

use hail_core::auth::SecretKey;
use hail_core::provisioning::LineState;
use provisioning_support::{Lab, RETRY_MAX, Scripted, account, eventually, lock, profile};
use serde_json::{Value, json};

const FIRST: &str = "pbx-first-4c1d97";
const SECOND: &str = "pbx-second-82ab03";
const RENEWED: &str = "pbx-second-renewed-5e07aa";
const RENAMED: &str = "Front desk";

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

fn renamed() -> Value {
    let mut second = account("second", "pbx.example");
    second["display_name"] = json!(RENAMED);
    second
}

fn change_second(lab: &Lab, second: Value, failures: usize) {
    for _ in 0..failures {
        lock(&lab.server.fake.scripted).push(Scripted {
            account: "second".to_owned(),
            status: 503,
            code: "unavailable",
            retry_after: None,
        });
    }
    lock(&lab.server.fake.passwords).insert("second".to_owned(), RENEWED.to_owned());
    *lock(&lab.server.fake.profile) = profile(vec![account("first", "pbx.example"), second]);
}

async fn rename_while_credentials_fail(lab: &Lab, failures: usize) {
    change_second(lab, renamed(), failures);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert!(!snapshot.problems.is_empty());
    assert_eq!(lab.engine.password("second").as_deref(), Some(SECOND));
    let applied = lock(&lab.engine.lines)["second"].line.account.clone();
    assert_eq!(applied.display_name.as_deref(), Some(RENAMED));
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_account_on_its_earlier_password_asks_again_until_a_new_one_arrives() {
    let lab = running().await;
    rename_while_credentials_fail(&lab, 2).await;
    let applies = count(&lab, "apply second");
    lab.timer.advance(RETRY_MAX);
    eventually("a repeated request", || {
        (count(&lab, "credentials second") == 3).then_some(())
    })
    .await;
    line_retry_scheduled(&lab).await;
    lab.timer.advance(RETRY_MAX);
    renewed(&lab).await;
    assert_eq!(lab.password("second").as_deref(), Some(RENEWED));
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
    rename_while_credentials_fail(&lab, 1).await;
    lab.halt().await;
    lab.launch();
    renewed(&lab).await;
    assert_eq!(lab.password("second").as_deref(), Some(RENEWED));
    assert_eq!(count(&lab, "credentials second"), 3);
    assert_eq!(count(&lab, "credentials first"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_moved_to_another_registrar_never_gets_its_earlier_password() {
    let lab = running().await;
    let applies = count(&lab, "apply second");
    change_second(&lab, account("second", "moved.example"), 1);
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.engine.keys(), vec!["first"]);
    assert_eq!(count(&lab, "apply second"), applies);
    assert!(lab.log().contains(&"remove second".to_owned()));
    let second = snapshot
        .accounts
        .iter()
        .find(|line| line.id.as_deref() == Some("second"))
        .unwrap();
    assert_eq!(second.state, LineState::NoCredentials);

    line_retry_scheduled(&lab).await;
    lab.timer.advance(RETRY_MAX);
    renewed(&lab).await;
    let applied = lock(&lab.engine.lines)["second"].line.account.clone();
    assert_eq!(applied.sip_server.domain, "moved.example");
    assert_eq!(count(&lab, "apply second"), applies + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_the_keychain_did_not_store_is_asked_for_again_after_a_restart() {
    let mut lab = running().await;
    let key = SecretKey::sip_password(lab.session.issuer(), "second");
    lock(&lab.guard.unsavable).insert(key);
    change_second(&lab, renamed(), 0);
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.engine.password("second").as_deref(), Some(RENEWED));
    assert_eq!(lab.password("second").as_deref(), Some(SECOND));
    let asked = count(&lab, "credentials second");
    lab.halt().await;
    lab.launch();
    eventually("a new request after the restart", || {
        (count(&lab, "credentials second") == asked + 1).then_some(())
    })
    .await;
    renewed(&lab).await;
}

const MOVED: &str = "moved.example";

fn fail_second_once(lab: &Lab) {
    lock(&lab.server.fake.scripted).push(Scripted {
        account: "second".to_owned(),
        status: 503,
        code: "unavailable",
        retry_after: None,
    });
}

fn sent_to_moved(lab: &Lab) -> Vec<String> {
    lock(&lab.engine.history)
        .iter()
        .filter(|registered| {
            registered.line.account.id == "second"
                && registered.line.account.sip_server.domain == MOVED
        })
        .map(|registered| registered.password.as_str().to_owned())
        .collect()
}

async fn delivered_after_the_restart(lab: &mut Lab, asked: usize) {
    lab.launch();
    eventually("the failed request after the restart", || {
        (count(lab, "credentials second") > asked).then_some(())
    })
    .await;
    lab.provisioning().sync_now().await.unwrap();
    eventually("the new password after the restart", || {
        (sent_to_moved(lab).last().map(String::as_str) == Some(RENEWED)).then_some(())
    })
    .await;
    assert!(!sent_to_moved(lab).iter().any(|password| password == SECOND));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_account_whose_new_password_was_not_stored_never_gets_the_earlier_one() {
    let mut lab = running().await;
    let key = SecretKey::sip_password(lab.session.issuer(), "second");
    lock(&lab.guard.unsavable).insert(key);
    change_second(&lab, account("second", MOVED), 0);
    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.password("second").as_deref(), Some(SECOND));
    let asked = count(&lab, "credentials second");
    lab.halt().await;
    fail_second_once(&lab);
    delivered_after_the_restart(&mut lab, asked).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_without_a_registrar_digest_keeps_its_password_from_a_moved_account() {
    let mut lab = running().await;
    lab.halt().await;
    let conn = rusqlite::Connection::open(lab.dir.path().join("hail.db")).unwrap();
    conn.execute(
        "UPDATE provisioning_credential SET registrar_digest = ''",
        [],
    )
    .unwrap();
    drop(conn);
    let asked = count(&lab, "credentials second");
    change_second(&lab, account("second", MOVED), 1);
    delivered_after_the_restart(&mut lab, asked).await;
}
