mod common;
mod provisioning_support;

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use hail_core::CoreEvent;
use hail_core::auth::{SecretKey, SecretStore};
use hail_core::history::{HistoryAccount, HistoryKind, HistoryQuery, NewEntry};
use hail_core::provisioning::{ProvisioningError, wipe_without_session};
use provisioning_support::{Lab, account, lock, profile};

fn entry(call_id: u64, account: HistoryAccount) -> NewEntry {
    NewEntry {
        call_id,
        account,
        kind: HistoryKind::Answered,
        peer: "sip:100@pbx.example".to_owned(),
        display_name: None,
        started: SystemTime::now() - Duration::from_secs(60 + call_id),
        duration: Duration::from_secs(12),
        connected: true,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    }
}

async fn stopped_with_data() -> Lab {
    let mut lab = Lab::start(
        profile(vec![
            account("first", "pbx.example"),
            account("second", "pbx.example"),
        ]),
        &[
            ("first", "pbx-first-4c1d97"),
            ("second", "pbx-second-82ab03"),
        ],
    )
    .await;
    lab.active(&["first", "second"]).await;
    let issuer = lab.session.issuer().as_str().to_owned();
    let history = lab.core().history();
    for entry in [
        entry(1, HistoryAccount::provisioned(&issuer, "first")),
        entry(2, HistoryAccount::manual("home")),
    ] {
        assert!(history.record(entry).await.unwrap());
    }
    lab.take().shutdown().await;
    assert_eq!(lab.cached_rows(), 3);
    lab
}

async fn remaining(lab: &Lab) -> Vec<u64> {
    let page = lab
        .core()
        .history()
        .page(HistoryQuery::first(50))
        .await
        .unwrap();
    page.entries.iter().map(|entry| entry.call_id).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_without_a_session_removes_the_passwords_cache_and_history_of_the_issuer() {
    let mut lab = stopped_with_data().await;
    let mut events = lab.core().subscribe().unwrap();
    let store: Arc<dyn SecretStore> = lab.guard.clone();
    let issuer = lab.session.issuer().clone();
    wipe_without_session(lab.core(), &store, &issuer)
        .await
        .unwrap();
    assert_eq!(lab.password("first"), None);
    assert_eq!(lab.password("second"), None);
    assert_eq!(lab.cached_rows(), 0);
    assert_eq!(remaining(&lab).await, [2]);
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
async fn a_password_left_behind_keeps_its_record_and_fails_the_wipe_until_it_is_gone() {
    let mut lab = stopped_with_data().await;
    let store: Arc<dyn SecretStore> = lab.guard.clone();
    let issuer = lab.session.issuer().clone();
    let stuck = SecretKey::sip_password(&issuer, "second");
    lock(&lab.guard.undeletable).insert(stuck.clone());
    assert_eq!(
        wipe_without_session(lab.core(), &store, &issuer).await,
        Err(ProvisioningError::WipeIncomplete)
    );
    assert_eq!(lab.password("first"), None);
    assert!(lab.password("second").is_some());
    assert_eq!(lab.cached_rows(), 1);
    assert!(remaining(&lab).await.iter().all(|id| *id != 1));

    lock(&lab.guard.undeletable).remove(&stuck);
    wipe_without_session(lab.core(), &store, &issuer)
        .await
        .unwrap();
    assert_eq!(lab.password("second"), None);
    assert_eq!(lab.cached_rows(), 0);
    lab.halt().await;
}
