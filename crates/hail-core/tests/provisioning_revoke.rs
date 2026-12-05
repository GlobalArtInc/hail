mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use hail_core::auth::{AuthError, SecretKey, SecretKind, SecretStore};
use hail_core::provisioning::ProvisioningStatus;
use provisioning_support::{Lab, Push, account, eventually, profile};
use serde_json::json;

const FIRST: &str = "pbx-first-4c1d97";
const SECOND: &str = "pbx-second-82ab03";
const DEADLINE: Duration = Duration::from_secs(5);

async fn provisioned() -> Lab {
    let lab = Lab::start(
        profile(vec![
            account("first", "pbx.example"),
            account("second", "pbx.example"),
        ]),
        &[("first", FIRST), ("second", SECOND)],
    )
    .await;
    lab.active(&["first", "second"]).await;
    lab.stream_open(1).await;
    assert_eq!(lab.cached_rows(), 3);
    lab
}

async fn wiped_within_deadline(lab: &Lab, since: Instant) {
    eventually("the wipe", || {
        matches!(lab.status(), ProvisioningStatus::Revoked { .. }).then_some(())
    })
    .await;
    assert!(
        since.elapsed() < DEADLINE,
        "the wipe took {:?}",
        since.elapsed()
    );
    assert_eq!(lab.status(), ProvisioningStatus::Revoked { complete: true });
    assert!(lab.engine.keys().is_empty());
    assert_eq!(lab.password("first"), None);
    assert_eq!(lab.password("second"), None);
    assert!(!format!("{:?}", lab.store).contains("SipPassword"));
    assert_eq!(lab.cached_rows(), 0);
    assert!(lab.snapshot().accounts.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_revoked_event_unregisters_and_wipes_within_five_seconds() {
    let lab = provisioned().await;
    let since = Instant::now();
    lab.server.push(Push::Event(json!({
        "id": "9",
        "type": "device_revoked",
        "time": "2026-12-05T10:00:00Z"
    })));
    wiped_within_deadline(&lab, since).await;
    let refresh = SecretKey::new(SecretKind::RefreshToken, lab.session.issuer());
    assert!(lab.store.load(&refresh).unwrap().is_none());
    assert_eq!(lab.session.access_token().await, Err(AuthError::SignedOut));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_after_session_revocation_wipes_within_five_seconds() {
    let lab = provisioned().await;
    let since = Instant::now();
    lab.server.push(Push::Close(4003));
    wiped_within_deadline(&lab, since).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rejected_token_that_cannot_be_refreshed_wipes_everything() {
    let lab = provisioned().await;
    lab.server.fake.revoked.store(true, Ordering::SeqCst);
    let since = Instant::now();
    lab.provisioning().sync_now().await.unwrap();
    wiped_within_deadline(&lab, since).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expired_token_is_refreshed_without_touching_the_lines() {
    let lab = provisioned().await;
    lab.clock.advance(Duration::from_secs(11 * 60));
    let snapshot = lab.provisioning().sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Online);
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_wipes_and_ends_the_session() {
    let mut lab = provisioned().await;
    lab.take().sign_out().await.unwrap();
    assert!(lab.engine.keys().is_empty());
    assert_eq!(lab.password("first"), None);
    assert_eq!(lab.cached_rows(), 0);
    assert_eq!(lab.session.access_token().await, Err(AuthError::SignedOut));
}
