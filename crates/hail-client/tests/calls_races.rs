mod support;

use std::time::Duration;

use hail_client::ErrorCode;
use hail_client::engine::{CallOp, EngineSignal, TransferView, ViewPhase};
use hail_client::wire::{CallMediaWire, CallPhaseWire, TransferRequestWire};
use hail_core::call_model::{EndReason, EngineCall, EngineCallState, EngineInput, TransferRef};
use hail_sip::EngineError;
use serde_json::json;

use support::calls::{Phone, call};
use support::{FakePort, WAIT, request, until};

const PEER: &str = "sip:201@pbx.example";

async fn talking(phone: &mut Phone) -> String {
    let id = phone.dial("201").await;
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Established))
        .await;
    id
}

fn transfer(id: u64) -> TransferView {
    TransferView {
        id: TransferRef::new(id),
        call: EngineCall::new(101),
        target: "sip:204@pbx.example".to_owned(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_after_the_skip_is_not_undone_by_the_older_snapshot() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    phone
        .skip(vec![phone.view(101, ViewPhase::Established, PEER)], vec![])
        .await;
    phone.state(
        101,
        EngineCallState::Held {
            local: false,
            remote: true,
        },
    );
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.remote_hold))
        .await;
    let state = phone.settle().await;
    assert!(call(&state, &id).unwrap().remote_hold);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_commanded_after_the_skip_is_left_out_of_the_reconcile() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    let mut seen = phone.view(101, ViewPhase::Established, PEER);
    seen.remote_hold = true;
    phone.skip(vec![seen], vec![]).await;
    assert_eq!(phone.on("call_hold", &id).await, Ok(json!(null)));
    let state = phone.settle().await;
    let held = call(&state, &id).unwrap();
    assert_eq!(held.media, CallMediaWire::HoldPending);
    assert!(!held.remote_hold);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_hold_or_resume_takes_the_engine_state_once_it_is_done() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    assert_eq!(phone.on("call_hold", &id).await, Ok(json!(null)));
    let mut seen = phone.view(101, ViewPhase::Established, PEER);
    phone.skip(vec![seen.clone()], vec![]).await;
    let state = phone.settle().await;
    assert_eq!(call(&state, &id).unwrap().media, CallMediaWire::HoldPending);
    seen.local_hold = true;
    phone.skip(vec![seen.clone()], vec![]).await;
    let state = phone.settle().await;
    assert_eq!(call(&state, &id).unwrap().media, CallMediaWire::Held);
    assert_eq!(phone.on("call_resume", &id).await, Ok(json!(null)));
    phone.skip(vec![seen.clone()], vec![]).await;
    let state = phone.settle().await;
    assert_eq!(
        call(&state, &id).unwrap().media,
        CallMediaWire::ResumePending
    );
    seen.local_hold = false;
    phone.skip(vec![seen], vec![]).await;
    let state = phone.settle().await;
    assert_eq!(call(&state, &id).unwrap().media, CallMediaWire::Live);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_snapshot_adds_and_withdraws_transfer_requests() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    let seen = phone.view(101, ViewPhase::Established, PEER);
    phone.skip(vec![seen.clone()], vec![transfer(5)]).await;
    let state = phone.settle().await;
    assert_eq!(
        call(&state, &id).unwrap().transfer_request,
        Some(TransferRequestWire {
            id: "5".to_owned(),
            target: "sip:204@pbx.example".to_owned(),
        })
    );
    phone.skip(vec![seen], vec![]).await;
    let state = phone.settle().await;
    assert!(call(&state, &id).unwrap().transfer_request.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_request_answered_during_the_reconcile_is_not_brought_back() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    phone.event(EngineInput::TransferRequested {
        call: EngineCall::new(101),
        target: "sip:204@pbx.example".to_owned(),
        id: TransferRef::new(5),
    });
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.transfer_request.is_some()))
        .await;
    phone
        .skip(
            vec![phone.view(101, ViewPhase::Established, PEER)],
            vec![transfer(5)],
        )
        .await;
    let accepted = phone
        .run("call_transfer_request_accept", json!({ "transferId": "5" }))
        .await;
    assert_eq!(accepted, Ok(json!(null)));
    let state = phone.settle().await;
    assert!(call(&state, &id).unwrap().transfer_request.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ended_during_the_reconcile_is_not_adopted_again() {
    let mut phone = Phone::start().await;
    let peer = "sip:300@pbx.example";
    phone.ring(7, peer).await;
    phone
        .skip(vec![phone.view(7, ViewPhase::Incoming, peer)], vec![])
        .await;
    phone.end(7, EndReason::RemoteHangup);
    phone.wait(|state| state.calls.is_empty()).await;
    let state = phone.settle().await;
    assert!(state.calls.is_empty(), "{:?}", state.calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mute_answered_during_the_reconcile_is_not_undone_by_the_snapshot() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    phone
        .skip(vec![phone.view(101, ViewPhase::Established, PEER)], vec![])
        .await;
    let muted = phone
        .run("call_set_mute", json!({ "callId": id, "muted": true }))
        .await;
    assert_eq!(muted, Ok(json!(null)));
    let state = phone.settle().await;
    assert!(call(&state, &id).unwrap().muted);
}

async fn mutes_sent(port: &FakePort, count: usize) {
    tokio::time::timeout(WAIT, async {
        while port
            .ops()
            .iter()
            .filter(|op| matches!(op, CallOp::Mute { .. }))
            .count()
            < count
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the mute was not sent to the engine");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_mute_is_reverted_only_when_no_newer_mute_followed() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    let mute = json!({ "callId": id, "muted": true });
    phone.rig.port.held_replies.send_replace(true);
    phone.rig.port.refuse_next(EngineError::Busy);
    let release = async {
        mutes_sent(&phone.rig.port, 2).await;
        phone.rig.port.held_replies.send_replace(false);
    };
    let (first, second, ()) = tokio::join!(
        phone.run("call_set_mute", mute.clone()),
        phone.run("call_set_mute", mute.clone()),
        release
    );
    assert_eq!(first, Err(ErrorCode::Busy));
    assert_eq!(second, Ok(json!(null)));
    assert!(call(&phone.current().await, &id).unwrap().muted);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_mute_report_waits_for_the_mute_in_flight() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone).await;
    phone.rig.port.held_replies.send_replace(true);
    let mute = request(json!({
        "cmd": "call_set_mute",
        "args": { "callId": id, "muted": true },
    }));
    let Phone {
        client,
        stream,
        mirror,
        rig,
        ..
    } = &mut phone;
    let port = &rig.port;
    let report = async {
        mutes_sent(port, 1).await;
        port.signal(EngineSignal::Muted {
            call: EngineCall::new(101),
            muted: false,
        });
        port.signal(EngineSignal::Call(EngineInput::CallState {
            call: EngineCall::new(101),
            state: EngineCallState::Held {
                local: false,
                remote: true,
            },
        }));
        until(stream, mirror, |state| {
            state.calls.iter().any(|call| call.remote_hold)
        })
        .await;
        port.held_replies.send_replace(false);
    };
    let (muted, ()) = tokio::join!(client.execute(mute), report);
    assert_eq!(muted, Ok(json!(null)));
    assert!(call(&phone.current().await, &id).unwrap().muted);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_left_incoming_is_answered_once_and_no_longer_declined() {
    let mut phone = Phone::start().await;
    let id = phone.ring(7, "sip:300@pbx.example").await;
    assert_eq!(phone.on("call_answer", &id).await, Ok(json!(null)));
    assert_eq!(phone.on("call_answer", &id).await, Ok(json!(null)));
    assert_eq!(phone.on("call_decline", &id).await, Err(ErrorCode::Refused));
    phone.state(7, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Established))
        .await;
    for cmd in ["call_answer", "call_decline"] {
        assert_eq!(phone.on(cmd, &id).await, Err(ErrorCode::Refused), "{cmd}");
    }
    assert_eq!(phone.ops(), [CallOp::Answer(EngineCall::new(7))]);
}
