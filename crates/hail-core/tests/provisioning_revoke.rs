mod common;
mod provisioning_support;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use hail_core::auth::{AuthError, SecretKey, SecretKind, SecretStore};
use hail_core::provisioning::{ENGINE_REMOVE_TIMEOUT, ProvisioningError, ProvisioningStatus};
use hail_proto::Secret;
use provisioning_support::{Lab, Push, RETRY_MAX, account, eventually, lock, profile};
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
    eventually("the session signed out", || {
        (!refresh_token_kept(&lab)).then_some(())
    })
    .await;
    assert_eq!(lab.session.access_token().await, Err(AuthError::SignedOut));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_revoked_event_wipes_within_five_seconds() {
    let lab = provisioned().await;
    let since = Instant::now();
    lab.server.push(Push::Event(json!({
        "id": "9",
        "type": "session_revoked",
        "time": "2026-12-05T10:00:00Z"
    })));
    wiped_within_deadline(&lab, since).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revocation_event_without_a_full_envelope_still_wipes() {
    let lab = provisioned().await;
    let since = Instant::now();
    lab.server
        .push(Push::Event(json!({ "id": "", "type": "device_revoked" })));
    wiped_within_deadline(&lab, since).await;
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

async fn revoked_while_the_sign_out_is_held() -> Lab {
    let lab = provisioned().await;
    assert!(!lab.provisioning().is_ending());
    let fake = &lab.server.fake;
    fake.revoke_hold.store(true, Ordering::SeqCst);
    lab.server.push(Push::Event(json!({
        "id": "9",
        "type": "device_revoked",
        "time": "2026-12-05T10:00:00Z"
    })));
    eventually("the held sign-out", || {
        (fake.revoke_requests.load(Ordering::SeqCst) == 1).then_some(())
    })
    .await;
    lab
}

fn release_the_sign_out(lab: &Lab) {
    lab.server.fake.revoke_hold.store(false, Ordering::SeqCst);
    lab.server.fake.revoke_release.notify_one();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_right_after_the_revocation_keeps_its_refresh_token() {
    let mut lab = revoked_while_the_sign_out_is_held().await;
    assert!(!matches!(lab.status(), ProvisioningStatus::Revoked { .. }));
    release_the_sign_out(&lab);
    eventually("the revocation", || {
        matches!(lab.status(), ProvisioningStatus::Revoked { .. }).then_some(())
    })
    .await;
    let refresh = SecretKey::new(SecretKind::RefreshToken, lab.session.issuer());
    lab.store
        .save(&refresh, &Secret::new("refresh-of-the-next-session"))
        .unwrap();
    lab.take().sign_out().await.unwrap();
    let kept = lab.store.load(&refresh).unwrap();
    assert_eq!(
        kept.as_ref().map(Secret::expose),
        Some("refresh-of-the-next-session")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wiped_lines_leave_the_snapshot_before_the_sign_out_ends() {
    let lab = revoked_while_the_sign_out_is_held().await;
    lab.settled("the wiped lines", |snapshot| snapshot.accounts.is_empty())
        .await;
    assert!(!matches!(lab.status(), ProvisioningStatus::Revoked { .. }));
    release_the_sign_out(&lab);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_session_is_ending_before_its_status_turns_revoked() {
    let lab = revoked_while_the_sign_out_is_held().await;
    assert!(lab.provisioning().is_ending());
    assert!(!matches!(lab.status(), ProvisioningStatus::Revoked { .. }));
    release_the_sign_out(&lab);
}

fn refresh_token_kept(lab: &Lab) -> bool {
    let refresh = SecretKey::new(SecretKind::RefreshToken, lab.session.issuer());
    lab.store.load(&refresh).unwrap().is_some()
}

async fn retry_sleep(lab: &Lab) {
    eventually("a wipe retry", || {
        (!lab.timer.pending().is_empty()).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn removals_run_together_and_a_hanging_engine_cannot_hold_up_the_wipe() {
    let lab = provisioned().await;
    lock(&lab.engine.stuck).extend(["first".to_owned(), "second".to_owned()]);
    lab.server.push(Push::Event(json!({
        "id": "9",
        "type": "device_revoked",
        "time": "2026-12-05T10:00:00Z"
    })));
    eventually("both removals started", || {
        let log = lab.log();
        (log.contains(&"remove first".to_owned()) && log.contains(&"remove second".to_owned()))
            .then_some(())
    })
    .await;
    assert_eq!(lab.password("first"), None);
    lab.timer.advance(ENGINE_REMOVE_TIMEOUT);
    lab.settled("the first wipe", |snapshot| {
        snapshot.status == ProvisioningStatus::Revoked { complete: false }
    })
    .await;
    eventually("the session signed out", || {
        (!refresh_token_kept(&lab)).then_some(())
    })
    .await;

    lock(&lab.engine.stuck).clear();
    retry_sleep(&lab).await;
    lab.timer.advance(RETRY_MAX);
    lab.settled("the repeated wipe", |snapshot| {
        snapshot.status == ProvisioningStatus::Revoked { complete: true }
    })
    .await;
    assert!(lab.engine.keys().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_the_keychain_keeps_at_sign_out_is_deleted_later() {
    let mut lab = provisioned().await;
    let first = SecretKey::sip_password(lab.session.issuer(), "first");
    lock(&lab.guard.undeletable).insert(first);
    let signed_out = lab.take().sign_out().await;
    assert_eq!(signed_out, Err(ProvisioningError::WipeIncomplete));
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
    assert_eq!(lab.password("second"), None);
    assert!(lab.engine.keys().is_empty());
    assert!(!refresh_token_kept(&lab));

    lock(&lab.guard.undeletable).clear();
    retry_sleep(&lab).await;
    lab.timer.advance(RETRY_MAX);
    eventually("the kept password deleted", || {
        (lab.password("first").is_none() && lab.cached_rows() == 0).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_session_on_the_same_server_stops_the_old_wipe_retries() {
    let mut lab = provisioned().await;
    let first = SecretKey::sip_password(lab.session.issuer(), "first");
    lock(&lab.guard.undeletable).insert(first);
    let signed_out = lab.take().sign_out().await;
    assert_eq!(signed_out, Err(ProvisioningError::WipeIncomplete));
    retry_sleep(&lab).await;

    lab.sign_in_again().await;
    lab.active(&["first", "second"]).await;
    lock(&lab.guard.undeletable).clear();
    for _ in 0..4 {
        lab.timer.advance(RETRY_MAX);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(lab.password("first").as_deref(), Some(FIRST));
    assert_eq!(lab.password("second").as_deref(), Some(SECOND));
    assert_eq!(lab.engine.keys(), vec!["first", "second"]);
}
