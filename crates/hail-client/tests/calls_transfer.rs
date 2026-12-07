mod support;

use hail_client::ErrorCode;
use hail_client::engine::{CallOp, EngineAccount};
use hail_client::wire::{
    CallMediaWire, CallPhaseWire, TransferKindWire, TransferRequestWire, TransferStageWire,
};
use hail_core::call_model::{
    EndReason, EngineCall, EngineCallState, EngineInput, TransferProgress, TransferRef,
};
use serde_json::json;

use support::calls::{Phone, call};

fn engine(id: u64) -> EngineCall {
    EngineCall::new(id)
}

async fn talking(phone: &mut Phone, target: &str, engine_id: u64) -> String {
    let id = phone.dial(target).await;
    phone.state(engine_id, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Established))
        .await;
    id
}

async fn consulting(phone: &mut Phone) -> (String, String) {
    let original = talking(phone, "201", 101).await;
    let account = phone.account.clone();
    let started = phone
        .run(
            "call_consult_start",
            json!({ "callId": original, "accountId": account, "target": "203" }),
        )
        .await
        .unwrap();
    let consult = started["callId"].as_str().unwrap().to_owned();
    assert_eq!(
        phone.ops()[1..],
        [
            CallOp::Hold(engine(101)),
            CallOp::Dial {
                account: EngineAccount(phone.line.get()),
                target: "sip:203@pbx.example".to_owned(),
            }
        ]
    );
    phone.state(
        101,
        EngineCallState::Held {
            local: true,
            remote: false,
        },
    );
    phone.state(102, EngineCallState::Established);
    let state = phone
        .wait(|state| {
            call(state, &consult).is_some_and(|call| call.phase == CallPhaseWire::Established)
        })
        .await;
    let first = call(&state, &original).unwrap();
    assert_eq!(first.transfer.kind, TransferKindWire::Consulting);
    assert_eq!(first.transfer.consult_id.as_deref(), Some(consult.as_str()));
    assert_eq!(
        call(&state, &consult).unwrap().consult_for.as_deref(),
        Some(original.as_str())
    );
    (original, consult)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blind_transfer_refers_the_call_and_follows_its_progress() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone, "201", 101).await;
    let refer = |target: &str| json!({ "callId": id, "target": target });
    assert_eq!(
        phone.run("call_transfer_blind", refer("x;y")).await,
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(
        phone.run("call_transfer_blind", refer("202")).await,
        Ok(json!(null))
    );
    assert_eq!(
        phone.ops().last(),
        Some(&CallOp::TransferBlind {
            call: engine(101),
            target: "sip:202@pbx.example".to_owned(),
        })
    );
    let state = phone.current().await;
    assert_eq!(
        call(&state, &id).unwrap().transfer.stage,
        Some(TransferStageWire::Requested)
    );
    phone.event(EngineInput::TransferProgress {
        call: engine(101),
        state: TransferProgress::Succeeded,
    });
    phone
        .wait(|state| {
            call(state, &id)
                .is_some_and(|call| call.transfer.stage == Some(TransferStageWire::Succeeded))
        })
        .await;
    phone.end(101, EndReason::Transferred);
    phone.wait(|state| state.calls.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_attended_transfer_replaces_the_call_and_hangs_up_the_consultation() {
    let mut phone = Phone::start().await;
    let (original, _) = consulting(&mut phone).await;
    assert_eq!(
        phone.on("call_transfer_complete", &original).await,
        Ok(json!(null))
    );
    assert_eq!(
        phone.ops().last(),
        Some(&CallOp::TransferAttended {
            call: engine(101),
            other: engine(102),
        })
    );
    phone.event(EngineInput::TransferProgress {
        call: engine(101),
        state: TransferProgress::Succeeded,
    });
    phone
        .wait(|state| {
            call(state, &original).is_some_and(|call| {
                call.transfer.kind == TransferKindWire::Attended
                    && call.transfer.stage == Some(TransferStageWire::Succeeded)
            })
        })
        .await;
    assert_eq!(phone.ops().last(), Some(&CallOp::Hangup(engine(102))));
    phone.end(102, EndReason::LocalHangup);
    phone.end(101, EndReason::Transferred);
    phone.wait(|state| state.calls.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_consultation_resumes_the_original_call() {
    let mut phone = Phone::start().await;
    let (original, _) = consulting(&mut phone).await;
    assert_eq!(
        phone.on("call_consult_cancel", &original).await,
        Ok(json!(null))
    );
    assert_eq!(phone.ops().last(), Some(&CallOp::Hangup(engine(102))));
    phone.end(102, EndReason::LocalHangup);
    let state = phone
        .wait(|state| {
            call(state, &original).is_some_and(|call| call.media == CallMediaWire::ResumePending)
        })
        .await;
    assert_eq!(state.calls.len(), 1);
    assert_eq!(
        call(&state, &original).unwrap().transfer.kind,
        TransferKindWire::None
    );
    assert_eq!(phone.ops().last(), Some(&CallOp::Resume(engine(101))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_request_from_the_far_end_is_rejected_or_accepted_on_the_same_account() {
    let mut phone = Phone::start().await;
    let id = talking(&mut phone, "201", 101).await;
    let ask = |phone: &Phone, transfer: u64| {
        phone.event(EngineInput::TransferRequested {
            call: engine(101),
            target: "sip:204@pbx.example".to_owned(),
            id: TransferRef::new(transfer),
        });
    };
    ask(&phone, 5);
    let state = phone
        .wait(|state| call(state, &id).is_some_and(|call| call.transfer_request.is_some()))
        .await;
    assert_eq!(
        call(&state, &id).unwrap().transfer_request,
        Some(TransferRequestWire {
            id: "5".to_owned(),
            target: "sip:204@pbx.example".to_owned(),
        })
    );
    let answer = |transfer: &str| json!({ "transferId": transfer });
    assert_eq!(
        phone.run("call_transfer_request_reject", answer("5")).await,
        Ok(json!(null))
    );
    assert_eq!(
        phone.ops().last(),
        Some(&CallOp::RejectTransfer {
            id: TransferRef::new(5),
            status: 603,
        })
    );
    ask(&phone, 6);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.transfer_request.is_some()))
        .await;
    assert_eq!(
        phone
            .run("call_transfer_request_accept", answer("77"))
            .await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(
        phone.run("call_transfer_request_accept", answer("6")).await,
        Ok(json!(null))
    );
    assert_eq!(
        phone.ops().last(),
        Some(&CallOp::AcceptTransfer(TransferRef::new(6)))
    );
    let state = phone.current().await;
    let accepted = state.calls.iter().find(|call| call.id != id).unwrap();
    assert_eq!(accepted.account_id, phone.account);
    assert_eq!(accepted.peer, "sip:204@pbx.example");
    assert!(call(&state, &id).unwrap().transfer_request.is_none());
}
