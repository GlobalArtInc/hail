mod common;
mod provisioning_support;

use hail_core::provisioning::{LineState, ProvisioningStatus};
use hail_proto::tolerant::UpdateReason;
use provisioning_support::{Lab, Push, account, contains, lock, profile};
use serde_json::json;

const FIRST: &str = "pbx-first-4c1d97";
const SECOND: &str = "pbx-second-82ab03";
const THIRD: &str = "pbx-third-e5f610";

fn lines() -> serde_json::Value {
    let mut future = account("future", "pbx.example");
    future["requires"] = json!(["teleport"]);
    profile(vec![
        account("first", "pbx.example"),
        future,
        account("second", "pbx.example"),
    ])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn passwords_are_fetched_at_registration_and_kept_only_in_the_secret_store() {
    let lab = Lab::start(
        lines(),
        &[("first", FIRST), ("second", SECOND), ("future", THIRD)],
    )
    .await;
    lab.active(&["first", "second"]).await;
    lab.settled("both lines active", |snapshot| {
        snapshot.status == ProvisioningStatus::Online
            && snapshot
                .accounts
                .iter()
                .filter(|account| account.state == LineState::Active)
                .count()
                == 2
    })
    .await;

    assert_eq!(
        lab.log(),
        vec![
            "credentials first",
            "apply first",
            "credentials second",
            "apply second"
        ]
    );
    assert_eq!(lab.engine.password("first").as_deref(), Some(FIRST));
    assert_eq!(lab.engine.password("second").as_deref(), Some(SECOND));
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
    assert_eq!(lab.password("second").as_deref(), Some(SECOND));
    assert_eq!(lab.password("future"), None);

    let snapshot = lab.snapshot();
    let future = snapshot
        .accounts
        .iter()
        .find(|account| account.id.as_deref() == Some("future"))
        .unwrap();
    assert!(matches!(
        &future.state,
        LineState::NeedsUpdate(UpdateReason::UnsupportedRequires { .. })
    ));

    let database = lab.database();
    assert!(contains(&database, "pbx.example"));
    for secret in [FIRST, SECOND, "access-1", "refresh-1"] {
        assert!(!contains(&database, secret), "the database holds {secret}");
        assert!(!format!("{snapshot:?}").contains(secret));
        assert!(!format!("{:?}", lab.provisioning()).contains(secret));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_profile_is_revalidated_and_a_change_is_applied_line_by_line() {
    let lab = Lab::start(
        profile(vec![
            account("first", "pbx.example"),
            account("second", "pbx.example"),
        ]),
        &[("first", FIRST), ("second", SECOND), ("third", THIRD)],
    )
    .await;
    lab.active(&["first", "second"]).await;
    lab.stream_open(1).await;
    let calls = lab.log().len();
    let tag = lab.server.fake.etag();

    lab.provisioning().sync_now().await.unwrap();
    assert_eq!(lab.log().len(), calls);
    let asked = lock(&lab.server.fake.if_none_match).clone();
    assert_eq!(asked.first(), Some(&None));
    assert_eq!(asked.last(), Some(&Some(tag)));

    *lock(&lab.server.fake.profile) = profile(vec![
        account("second", "other.example"),
        account("third", "pbx.example"),
    ]);
    lab.server.push(Push::Event(json!({
        "id": "1",
        "type": "profile_changed",
        "time": "2026-12-05T10:00:00Z"
    })));
    lab.active(&["second", "third"]).await;
    lab.settled("the new lines active", |snapshot| {
        snapshot
            .accounts
            .iter()
            .all(|account| account.state == LineState::Active)
            && snapshot.accounts.len() == 2
    })
    .await;

    assert_eq!(
        lab.log()[calls..],
        [
            "remove first",
            "credentials second",
            "apply second",
            "credentials third",
            "apply third"
        ]
    );
    let moved = lock(&lab.engine.lines)["second"].clone();
    assert_eq!(moved.line.account.sip_server.domain, "other.example");
    assert_eq!(moved.auth_user, "auth-second");
    assert_eq!(lab.password("first"), None);
    assert_eq!(lab.password("third").as_deref(), Some(THIRD));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_the_server_no_longer_delivers_is_removed_with_its_password() {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", FIRST)],
    )
    .await;
    lab.active(&["first"]).await;
    lock(&lab.server.fake.passwords).clear();
    *lock(&lab.server.fake.profile) = profile(vec![account("first", "moved.example")]);

    lab.provisioning().sync_now().await.unwrap();

    assert!(lab.engine.keys().is_empty());
    assert_eq!(lab.password("first"), None);
    assert_eq!(
        lab.snapshot().accounts[0].state,
        LineState::Refused { status: 404 }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_of_another_schema_version_keeps_the_applied_lines() {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", FIRST), ("second", SECOND)],
    )
    .await;
    lab.active(&["first"]).await;
    let mut newer = profile(vec![account("second", "pbx.example")]);
    newer["schema_version"] = json!(2);
    *lock(&lab.server.fake.profile) = newer;
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::UpdateRequired);
    assert_eq!(lab.engine.keys(), vec!["first"]);
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
}
