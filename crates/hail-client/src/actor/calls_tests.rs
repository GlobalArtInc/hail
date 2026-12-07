use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use hail_core::call_model::{
    AccountRef, Action, CallModel, CallRecord, Config, EndReason, EngineCall, EngineCallState,
    EngineInput, Input, Notice,
};
use hail_core::provisioning::{Provisioning, ProvisioningStatus};
use hail_proto::discovery::Issuer;
use serde_json::Value;
use tokio::sync::oneshot;

use super::calls::{CallMeta, Owner};
use super::session_end_tests::calls;
use super::signin_tests::{Fake, finished_sign_in, serve};
use super::tests::{Harness, WAIT};
use crate::error::ErrorCode;

pub(super) fn ended_calls() -> Vec<CallRecord> {
    let mut model = CallModel::new(Config::default());
    let mut records = Vec::new();
    for pair in [[1, 2], [3, 4]] {
        records.extend(ended_pair(&mut model, pair));
    }
    records
}

fn ended_pair(model: &mut CallModel, pair: [u64; 2]) -> Vec<CallRecord> {
    let mut records = Vec::new();
    for engine in pair {
        model
            .apply(Input::Engine(EngineInput::IncomingCall {
                call: EngineCall::new(engine),
                account: AccountRef::new(1),
                peer: "sip:300@pbx.example".to_owned(),
                display_name: None,
            }))
            .unwrap();
    }
    for engine in pair {
        let actions = model
            .apply(Input::Engine(EngineInput::CallState {
                call: EngineCall::new(engine),
                state: EngineCallState::Terminated {
                    reason: EndReason::RemoteHangup,
                    sip_status: None,
                },
            }))
            .unwrap();
        records.extend(actions.into_iter().filter_map(|action| match action {
            Action::Notify(Notice::CallEnded(record)) => Some(record),
            _ => None,
        }));
    }
    records
}

pub(super) fn meta(owner: Owner) -> CallMeta {
    CallMeta {
        account_id: "first".to_owned(),
        owner,
        started: SystemTime::now(),
        answered: None,
        muted: false,
        mute_seq: 0,
        mutes_in_flight: 0,
        touched: 0,
    }
}

pub(super) async fn queued_work_done(harness: &mut Harness) {
    let (reply, answer) = oneshot::channel();
    harness.actor.spawn_bound(reply, async { Ok(Value::Null) });
    assert_eq!(harness.drive(answer).await, Ok(Value::Null));
}

async fn sign_out(harness: &mut Harness) -> Result<Value, ErrorCode> {
    let (reply, answer) = oneshot::channel();
    harness.actor.sign_out(reply);
    harness.drive(answer).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_record_of_a_call_whose_session_has_ended_is_dropped() {
    let fake = serve().await;
    let mut harness = Harness::start().await;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let server = harness.actor.auth.discover(&fake.issuer).await.unwrap();
    let signed_in = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(signed_in, &server).unwrap();
    let session = Arc::downgrade(harness.actor.provisioning.as_ref().unwrap());
    let provisioned = || Owner::Provisioned {
        issuer: issuer.clone(),
        session: session.clone(),
        account: "first".to_owned(),
    };
    let records = ended_calls();
    let (live, late) = (&records[0], &records[1]);

    harness
        .actor
        .calls
        .meta
        .insert(live.call, meta(provisioned()));
    harness
        .actor
        .calls
        .meta
        .insert(late.call, meta(provisioned()));
    harness.actor.record_call(live);
    queued_work_done(&mut harness).await;
    assert_eq!(calls(&harness).await, [live.call.get()]);

    assert_eq!(sign_out(&mut harness).await, Ok(Value::Null));
    assert!(calls(&harness).await.is_empty());
    harness.actor.record_call(late);
    queued_work_done(&mut harness).await;
    assert!(calls(&harness).await.is_empty());

    harness
        .actor
        .calls
        .meta
        .insert(late.call, meta(Owner::Manual("home".to_owned())));
    harness.actor.record_call(late);
    queued_work_done(&mut harness).await;
    assert_eq!(calls(&harness).await, [late.call.get()]);
    harness.stop().await;
}

pub(super) async fn revoked_by_the_server(harness: &Harness, fake: &Fake) {
    fake.ended.store(true, Ordering::SeqCst);
    let provisioning = Arc::clone(harness.actor.provisioning.as_ref().unwrap());
    let _ = provisioning.sync_now().await;
    tokio::time::timeout(WAIT, async {
        while !matches!(
            provisioning.snapshot().status,
            ProvisioningStatus::Revoked { .. }
        ) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the server did not end the session");
    fake.ended.store(false, Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_record_of_a_call_from_a_revoked_or_replaced_session_is_dropped() {
    let fake = serve().await;
    let mut harness = Harness::start().await;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let other: Issuer = "https://other.example".parse().unwrap();
    let server = harness.actor.auth.discover(&fake.issuer).await.unwrap();
    let first = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(first, &server).unwrap();
    let earlier = Arc::downgrade(harness.actor.provisioning.as_ref().unwrap());
    let owner = |issuer: &Issuer, session: &Weak<Provisioning>| Owner::Provisioned {
        issuer: issuer.clone(),
        session: session.clone(),
        account: "first".to_owned(),
    };
    let records = ended_calls();
    let record = |harness: &mut Harness, index: usize, owner: Owner| {
        let ended = records[index].clone();
        harness.actor.calls.meta.insert(ended.call, meta(owner));
        harness.actor.record_call(&ended);
        ended.call.get()
    };

    record(&mut harness, 0, owner(&other, &earlier));
    queued_work_done(&mut harness).await;
    assert!(calls(&harness).await.is_empty());

    revoked_by_the_server(&harness, &fake).await;
    record(&mut harness, 1, owner(&issuer, &earlier));
    queued_work_done(&mut harness).await;
    assert!(calls(&harness).await.is_empty());

    let second = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.attach(second, &server).unwrap();
    let current = Arc::downgrade(harness.actor.provisioning.as_ref().unwrap());
    record(&mut harness, 2, owner(&issuer, &earlier));
    let kept = record(&mut harness, 3, owner(&issuer, &current));
    record(&mut harness, 0, Owner::Unknown);
    queued_work_done(&mut harness).await;
    assert_eq!(calls(&harness).await, [kept]);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repeated_end_of_the_same_call_is_recorded_once() {
    let mut harness = Harness::start().await;
    let records = ended_calls();
    let record = &records[0];
    harness
        .actor
        .calls
        .meta
        .insert(record.call, meta(Owner::Manual("home".to_owned())));
    harness.actor.record_call(record);
    std::thread::sleep(std::time::Duration::from_millis(5));
    harness.actor.record_call(record);
    queued_work_done(&mut harness).await;
    assert_eq!(calls(&harness).await, [record.call.get()]);
    harness.stop().await;
}
