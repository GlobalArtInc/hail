use std::sync::Arc;

use hail_core::history::HistoryAccount;
use hail_core::provisioning::ProvisioningStatus;
use hail_proto::discovery::Issuer;
use tokio::sync::oneshot;

use super::call_history::still_running;
use super::calls::Owner;
use super::calls_tests::{ended_calls, meta, queued_work_done, revoked_by_the_server};
use super::session_end_tests::{calls, record};
use super::signin_tests::{finished_sign_in, serve};
use super::tests::Harness;
use super::{SessionState, Work};

#[test]
fn a_record_is_written_only_while_the_session_runs_and_is_not_ending() {
    for (ending, status, running) in [
        (false, ProvisioningStatus::Online, true),
        (false, ProvisioningStatus::Offline, true),
        (true, ProvisioningStatus::Online, false),
        (false, ProvisioningStatus::Revoked { complete: true }, false),
        (
            false,
            ProvisioningStatus::Revoked { complete: false },
            false,
        ),
        (
            false,
            ProvisioningStatus::SignedOut { complete: true },
            false,
        ),
    ] {
        assert_eq!(
            still_running(ending, &status),
            running,
            "{ending} {status:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ends_while_the_server_revokes_leaves_no_record_after_the_wipe() {
    let fake = serve().await;
    let mut harness = Harness::start().await;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let server = harness.actor.auth.discover(&fake.issuer).await.unwrap();
    let signed_in = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(signed_in, &server).unwrap();
    record(
        &harness,
        90,
        HistoryAccount::provisioned("https://other.example", "first"),
    )
    .await;
    record(&harness, 91, HistoryAccount::manual("home")).await;

    let (release, held) = oneshot::channel::<()>();
    harness.actor.queue(None, async move {
        let _ = held.await;
        Work::Ended
    });
    let ended = ended_calls().remove(0);
    let session = Arc::downgrade(harness.actor.provisioning.as_ref().unwrap());
    harness.actor.calls.meta.insert(
        ended.call,
        meta(Owner::Provisioned {
            issuer: issuer.clone(),
            session,
            account: "first".to_owned(),
        }),
    );
    harness.actor.record_call(&ended);

    revoked_by_the_server(&harness, &fake).await;
    harness.actor.observe();
    assert!(matches!(harness.actor.session, SessionState::Revoked(_)));
    release.send(()).unwrap();
    queued_work_done(&mut harness).await;

    let mut left = calls(&harness).await;
    left.sort_unstable();
    assert_eq!(left, [90, 91]);
    harness.stop().await;
}
