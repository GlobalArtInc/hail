mod common;
mod provisioning_support;

use std::time::{Duration, SystemTime};

use hail_core::CoreEvent;
use hail_core::history::{HistoryAccount, HistoryKind, HistoryQuery, NewEntry};
use hail_core::provisioning::ProvisioningStatus;
use provisioning_support::{Lab, Push, account, eventually, profile};
use serde_json::json;

fn entry(call_id: u64, account: HistoryAccount) -> NewEntry {
    NewEntry {
        call_id,
        account,
        kind: HistoryKind::Answered,
        peer: "sip:100@pbx.example".to_owned(),
        display_name: Some("Front desk".to_owned()),
        started: SystemTime::now() - Duration::from_secs(60 + call_id),
        duration: Duration::from_secs(12),
        connected: true,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    }
}

async fn lab_with_history() -> Lab {
    let lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", "pbx-first-4c1d97")],
    )
    .await;
    lab.active(&["first"]).await;
    lab.stream_open(1).await;
    let issuer = lab.session.issuer().as_str().to_owned();
    let history = lab.core().history();
    let entries = [
        entry(1, HistoryAccount::provisioned(&issuer, "first")),
        entry(2, HistoryAccount::provisioned(&issuer, "first")),
        entry(3, HistoryAccount::manual("home")),
        entry(
            4,
            HistoryAccount::provisioned("https://other.example", "first"),
        ),
    ];
    for entry in entries {
        assert!(history.record(entry).await.unwrap());
    }
    lab
}

async fn remaining(lab: &Lab) -> Vec<u64> {
    let page = lab
        .core()
        .history()
        .page(HistoryQuery::first(50))
        .await
        .unwrap();
    let mut ids: Vec<u64> = page.entries.iter().map(|entry| entry.call_id).collect();
    ids.sort_unstable();
    ids
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_out_deletes_the_history_of_the_provisioned_accounts_only() {
    let mut lab = lab_with_history().await;
    assert_eq!(remaining(&lab).await, [1, 2, 3, 4]);
    let mut events = lab.core().subscribe().unwrap();
    lab.take().sign_out().await.unwrap();
    assert_eq!(remaining(&lab).await, [3, 4]);
    let mut heard = false;
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(200), events.recv()).await
    {
        heard |= event == CoreEvent::HistoryChanged;
    }
    assert!(heard);
    lab.halt().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_device_loses_the_same_history() {
    let mut lab = lab_with_history().await;
    lab.server.push(Push::Event(json!({
        "id": "9",
        "type": "device_revoked",
        "time": "2026-12-05T10:00:00Z"
    })));
    eventually("the wipe", || {
        matches!(lab.status(), ProvisioningStatus::Revoked { complete: true }).then_some(())
    })
    .await;
    assert_eq!(remaining(&lab).await, [3, 4]);
    lab.halt().await;
}
