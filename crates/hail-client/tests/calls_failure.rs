mod support;

use hail_client::wire::{CallFailureReasonWire, CallFailureWire, WireState};
use hail_core::call_model::{EndReason, EngineCallState};
use serde_json::json;

use support::calls::Phone;

fn failure(state: &WireState) -> Option<CallFailureWire> {
    state.last_call_failure.clone()
}

async fn fail(phone: &mut Phone, engine: u64, reason: EndReason, status: Option<u16>) {
    phone.state(
        engine,
        EngineCallState::Terminated {
            reason,
            sip_status: status,
        },
    );
    phone.wait(|state| state.calls.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dial_the_server_refuses_leaves_the_last_failure_and_a_new_one_replaces_it() {
    let mut phone = Phone::start().await;
    assert_eq!(failure(&phone.current().await), None);

    phone.dial("999").await;
    fail(
        &mut phone,
        101,
        EndReason::Rejected { status: 404 },
        Some(404),
    )
    .await;
    assert_eq!(
        failure(&phone.current().await),
        Some(CallFailureWire {
            seq: 1,
            peer: "sip:999@pbx.example".to_owned(),
            account_id: phone.account.clone(),
            reason: CallFailureReasonWire::Rejected,
            status: Some(404),
        })
    );

    phone.dial("999").await;
    fail(&mut phone, 102, EndReason::Busy, Some(486)).await;
    let second = failure(&phone.current().await).unwrap();
    assert_eq!(
        (second.seq, second.reason, second.status),
        (2, CallFailureReasonWire::Busy, Some(486))
    );

    phone.dial("999").await;
    fail(&mut phone, 103, EndReason::Network, None).await;
    let third = failure(&phone.current().await).unwrap();
    assert_eq!(
        (third.seq, third.reason, third.status),
        (3, CallFailureReasonWire::Network, None)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_that_end_without_a_failure_leave_the_last_one_alone() {
    let mut phone = Phone::start().await;
    phone.dial("999").await;
    fail(&mut phone, 101, EndReason::Failed, None).await;
    let kept = failure(&phone.current().await);
    assert_eq!(kept.as_ref().map(|kept| kept.seq), Some(1));

    let id = phone.dial("201").await;
    assert_eq!(phone.on("call_hangup", &id).await, Ok(json!(null)));
    fail(&mut phone, 102, EndReason::LocalHangup, None).await;

    phone.dial("201").await;
    fail(&mut phone, 103, EndReason::NoAnswer, Some(487)).await;

    phone.dial("201").await;
    phone.state(104, EngineCallState::Established);
    phone
        .wait(|state| state.calls.iter().any(|call| call.answered_at_ms.is_some()))
        .await;
    fail(&mut phone, 104, EndReason::RemoteHangup, None).await;

    phone.ring(7, "sip:300@pbx.example").await;
    fail(&mut phone, 7, EndReason::NoAnswer, Some(487)).await;
    phone.ring(8, "sip:301@pbx.example").await;
    fail(&mut phone, 8, EndReason::Network, None).await;

    assert_eq!(failure(&phone.current().await), kept);
}
