mod support;

use hail_client::ErrorCode;
use hail_client::engine::{
    CallOp, EngineAccount, EngineSignal, FaultKind, LineRegistration, RegistrationFault,
};
use hail_client::wire::{
    AccountStatusWire, CallDirectionWire, CallMediaWire, CallPhaseWire, RegistrationReasonWire,
};
use hail_core::call_model::{EndReason, EngineCall, EngineCallState, EngineInput};
use hail_core::history::HistoryKind;
use hail_sip::EngineError;
use serde_json::json;

use support::calls::{Phone, call};
use support::request;

fn engine(id: u64) -> EngineCall {
    EngineCall::new(id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dialled_number_becomes_a_uri_on_the_account_domain_and_follows_the_engine() {
    let mut phone = Phone::start().await;
    let id = phone.dial(" 201 ").await;
    assert_eq!(
        phone.ops(),
        [CallOp::Dial {
            account: EngineAccount(phone.line.get()),
            target: "sip:201@pbx.example".to_owned(),
        }]
    );
    let state = phone.current().await;
    let placed = call(&state, &id).unwrap();
    assert_eq!(placed.account_id, phone.account);
    assert_eq!(placed.peer, "sip:201@pbx.example");
    assert_eq!(placed.direction, CallDirectionWire::Outgoing);
    assert!(placed.started_at_ms > 0 && placed.answered_at_ms.is_none());
    phone.state(101, EngineCallState::Ringing);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Ringing))
        .await;
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.answered_at_ms.is_some()))
        .await;
    assert_eq!(phone.on("call_hangup", &id).await, Ok(json!(null)));
    assert_eq!(phone.ops().last(), Some(&CallOp::Hangup(engine(101))));
    assert!(call(&phone.current().await, &id).unwrap().ending);
    phone.end(101, EndReason::LocalHangup);
    phone.wait(|state| state.calls.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_with_a_port_dials_and_transfers_on_the_port_it_registers_on() {
    let mut phone = Phone::start_with(request(json!({
        "cmd": "manual_create",
        "args": {
            "label": "Port PBX", "username": "alice", "domain": "pbx.example", "port": 5062,
            "transport": "tls", "srtp": "required", "password": "pass-5162"
        }
    })))
    .await;
    let id = phone.dial("201").await;
    assert_eq!(
        phone.ops(),
        [CallOp::Dial {
            account: EngineAccount(phone.line.get()),
            target: "sip:201@pbx.example:5062".to_owned(),
        }]
    );
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Established))
        .await;
    assert_eq!(
        phone
            .run(
                "call_transfer_blind",
                json!({ "callId": id, "target": "202" })
            )
            .await,
        Ok(json!(null))
    );
    assert_eq!(
        phone.ops().last(),
        Some(&CallOp::TransferBlind {
            call: engine(101),
            target: "sip:202@pbx.example:5062".to_owned(),
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_or_account_that_fails_validation_never_reaches_the_engine() {
    let mut phone = Phone::start().await;
    let account = phone.account.clone();
    let long = "1".repeat(257);
    for target in [
        "",
        "alice",
        "12+3",
        "20\u{7}1",
        "sip:alice:secret@pbx.example",
        "sip:alice@pbx.example;user=phone",
        long.as_str(),
    ] {
        let outcome = phone
            .run(
                "call_dial",
                json!({ "accountId": account, "target": target }),
            )
            .await;
        assert_eq!(outcome, Err(ErrorCode::InvalidArgument), "{target:?}");
    }
    let unknown = phone
        .run(
            "call_dial",
            json!({ "accountId": "nobody", "target": "201" }),
        )
        .await;
    assert_eq!(unknown, Err(ErrorCode::NotFound));
    phone.rig.port.signal(EngineSignal::Registration {
        account: EngineAccount(phone.line.get()),
        state: LineRegistration::Failed(RegistrationFault {
            kind: FaultKind::Forbidden,
            status: Some(403),
            text: Some("403 Forbidden".to_owned()),
        }),
    });
    phone
        .wait(|state| state.accounts[0].status == AccountStatusWire::Failed)
        .await;
    let unregistered = phone
        .run(
            "call_dial",
            json!({ "accountId": account, "target": "201" }),
        )
        .await;
    assert_eq!(unregistered, Err(ErrorCode::Unavailable));
    assert!(phone.ops().is_empty(), "{:?}", phone.ops());
    assert!(phone.current().await.calls.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_registration_reaches_the_state_with_the_server_reply() {
    let mut phone = Phone::start().await;
    assert!(
        phone.current().await.accounts[0]
            .registration_failure
            .is_none()
    );
    phone.rig.port.signal(EngineSignal::Registration {
        account: EngineAccount(phone.line.get()),
        state: LineRegistration::Failed(RegistrationFault {
            kind: FaultKind::Forbidden,
            status: Some(403),
            text: Some("403 Forbidden".to_owned()),
        }),
    });
    phone
        .wait(|state| state.accounts[0].status == AccountStatusWire::Failed)
        .await;
    let failure = phone.current().await.accounts[0]
        .registration_failure
        .clone()
        .unwrap();
    assert_eq!(failure.reason, RegistrationReasonWire::Forbidden);
    assert_eq!(failure.status, Some(403));
    assert_eq!(failure.text.as_deref(), Some("403 Forbidden"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_incoming_call_is_answered_and_a_second_one_waits_on_the_next_line() {
    let mut phone = Phone::start().await;
    let first = phone.ring(7, "sip:300@pbx.example").await;
    let state = phone.current().await;
    let ringing = call(&state, &first).unwrap();
    assert_eq!(ringing.direction, CallDirectionWire::Incoming);
    assert_eq!(ringing.display_name.as_deref(), Some("Caller"));
    assert_eq!(ringing.account_id, phone.account);
    assert_eq!(phone.on("call_answer", &first).await, Ok(json!(null)));
    assert_eq!(phone.ops(), [CallOp::Answer(engine(7))]);
    phone.state(7, EngineCallState::Established);
    phone
        .wait(|state| {
            call(state, &first).is_some_and(|call| call.phase == CallPhaseWire::Established)
        })
        .await;
    let second = phone.ring(8, "sip:301@pbx.example").await;
    let state = phone.current().await;
    assert_eq!(call(&state, &second).unwrap().line, 1);
    assert_eq!(phone.on("call_answer", &second).await, Ok(json!(null)));
    assert_eq!(
        phone.ops()[1..],
        [CallOp::Hold(engine(7)), CallOp::Answer(engine(8))]
    );
    let state = phone.current().await;
    assert_eq!(
        call(&state, &first).unwrap().media,
        CallMediaWire::HoldPending
    );
    assert_eq!(
        call(&state, &second).unwrap().phase,
        CallPhaseWire::Answering
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_caller_cancelled_can_no_longer_be_answered() {
    let mut phone = Phone::start().await;
    let declined = phone.ring(7, "sip:300@pbx.example").await;
    assert_eq!(phone.on("call_decline", &declined).await, Ok(json!(null)));
    assert_eq!(
        phone.ops(),
        [CallOp::Reject {
            call: engine(7),
            status: 603
        }]
    );
    phone.end(7, EndReason::LocalReject);
    phone.wait(|state| state.calls.is_empty()).await;

    let cancelled = phone.ring(8, "sip:301@pbx.example").await;
    phone.end(8, EndReason::RemoteHangup);
    phone.wait(|state| state.calls.is_empty()).await;
    assert_eq!(
        phone.on("call_answer", &cancelled).await,
        Err(ErrorCode::NotFound)
    );

    let vanished = phone.ring(9, "sip:302@pbx.example").await;
    phone.rig.port.refuse_next(EngineError::UnknownCall);
    assert_eq!(
        phone.on("call_answer", &vanished).await,
        Err(ErrorCode::NotFound)
    );
    let state = phone.current().await;
    assert_eq!(
        call(&state, &vanished).unwrap().phase,
        CallPhaseWire::Incoming
    );
    assert!(!phone.ops().contains(&CallOp::Answer(engine(8))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_on_an_unknown_or_unready_call_is_refused_before_the_engine() {
    let mut phone = Phone::start().await;
    for cmd in [
        "call_answer",
        "call_decline",
        "call_hangup",
        "call_hold",
        "call_resume",
        "call_transfer_complete",
        "call_consult_cancel",
    ] {
        assert_eq!(phone.on(cmd, "99").await, Err(ErrorCode::NotFound), "{cmd}");
    }
    assert_eq!(
        phone.on("call_hangup", "007").await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(
        phone.on("call_hangup", "1x").await,
        Err(ErrorCode::InvalidArgument)
    );
    let ringing = phone.ring(7, "sip:300@pbx.example").await;
    assert_eq!(
        phone.on("call_hangup", &format!("0{ringing}")).await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(
        phone.on("call_hold", &ringing).await,
        Err(ErrorCode::Refused)
    );
    assert_eq!(
        phone.on("call_transfer_complete", &ringing).await,
        Err(ErrorCode::Refused)
    );
    let refused = [
        ("call_dtmf", json!({ "callId": ringing, "digits": "1" })),
        ("call_set_mute", json!({ "callId": ringing, "muted": true })),
        (
            "call_transfer_blind",
            json!({ "callId": ringing, "target": "202" }),
        ),
    ];
    for (cmd, args) in refused {
        assert_eq!(phone.run(cmd, args).await, Err(ErrorCode::Refused), "{cmd}");
    }
    assert!(phone.ops().is_empty(), "{:?}", phone.ops());
}

#[tokio::test(flavor = "multi_thread")]
async fn hold_is_sent_once_and_dtmf_needs_a_live_call() {
    let mut phone = Phone::start().await;
    let id = phone.dial("201").await;
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Established))
        .await;
    let (first, second) = tokio::join!(phone.on("call_hold", &id), phone.on("call_hold", &id));
    assert_eq!((first, second), (Ok(json!(null)), Ok(json!(null))));
    let holds = phone
        .ops()
        .iter()
        .filter(|op| **op == CallOp::Hold(engine(101)))
        .count();
    assert_eq!(holds, 1);
    phone.state(
        101,
        EngineCallState::Held {
            local: true,
            remote: false,
        },
    );
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.media == CallMediaWire::Held))
        .await;
    let dtmf = |digits: &str| json!({ "callId": id, "digits": digits });
    assert_eq!(
        phone.run("call_dtmf", dtmf("1")).await,
        Err(ErrorCode::Refused)
    );
    assert_eq!(phone.on("call_resume", &id).await, Ok(json!(null)));
    assert_eq!(phone.ops().last(), Some(&CallOp::Resume(engine(101))));
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| call(state, &id).is_some_and(|call| call.media == CallMediaWire::Live))
        .await;
    assert_eq!(phone.run("call_dtmf", dtmf("12#A")).await, Ok(json!(null)));
    for wrong in ["12x", "", &"1".repeat(33)] {
        let outcome = phone.run("call_dtmf", dtmf(wrong)).await;
        assert_eq!(outcome, Err(ErrorCode::InvalidArgument), "{wrong}");
    }
    let sent: Vec<_> = phone
        .ops()
        .into_iter()
        .filter(|op| matches!(op, CallOp::Dtmf { .. }))
        .collect();
    assert_eq!(
        sent,
        [CallOp::Dtmf {
            call: engine(101),
            digits: "12#A".to_owned()
        }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mute_belongs_to_one_call() {
    let mut phone = Phone::start().await;
    let id = phone.dial("201").await;
    phone.state(101, EngineCallState::Established);
    let mute = |muted: bool| json!({ "callId": id, "muted": muted });
    phone.rig.port.refuse_next(EngineError::Stopped);
    assert_eq!(
        phone.run("call_set_mute", mute(true)).await,
        Err(ErrorCode::Unavailable)
    );
    assert!(!call(&phone.current().await, &id).unwrap().muted);
    for _ in 0..2 {
        assert_eq!(
            phone.run("call_set_mute", mute(true)).await,
            Ok(json!(null))
        );
    }
    assert!(call(&phone.current().await, &id).unwrap().muted);
    let muted = CallOp::Mute {
        call: engine(101),
        muted: true,
    };
    let mutes: Vec<_> = phone
        .ops()
        .into_iter()
        .filter(|op| matches!(op, CallOp::Mute { .. }))
        .collect();
    assert_eq!(mutes, [muted.clone(), muted]);
    let next = phone.dial("202").await;
    phone.state(102, EngineCallState::Established);
    let state = phone
        .wait(|state| call(state, &next).is_some_and(|call| call.answered_at_ms.is_some()))
        .await;
    assert!(call(&state, &id).unwrap().muted);
    assert!(!call(&state, &next).unwrap().muted);
    phone.end(101, EndReason::RemoteHangup);
    phone.end(102, EndReason::RemoteHangup);
    phone.wait(|state| state.calls.is_empty()).await;
    let last = phone.dial("203").await;
    phone.state(103, EngineCallState::Established);
    let state = phone
        .wait(|state| call(state, &last).is_some_and(|call| call.answered_at_ms.is_some()))
        .await;
    assert!(!call(&state, &last).unwrap().muted);
    assert_eq!(
        phone
            .ops()
            .iter()
            .filter(|op| matches!(op, CallOp::Mute { .. }))
            .count(),
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn do_not_disturb_refuses_an_incoming_call_without_using_a_line() {
    let mut phone = Phone::start().await;
    let enable = |enabled: bool| json!({ "enabled": enabled });
    assert_eq!(
        phone.run("call_set_dnd", enable(true)).await,
        Ok(json!(null))
    );
    assert!(phone.current().await.do_not_disturb);
    phone.event(EngineInput::IncomingCall {
        call: engine(9),
        account: phone.line,
        peer: "sip:300@pbx.example".to_owned(),
        display_name: None,
    });
    let refused = CallOp::Reject {
        call: engine(9),
        status: 486,
    };
    tokio::time::timeout(support::WAIT, async {
        while !phone.ops().contains(&refused) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the incoming call was not refused");
    assert!(phone.current().await.calls.is_empty());
    assert_eq!(
        phone.run("call_set_dnd", enable(false)).await,
        Ok(json!(null))
    );
    phone.ring(10, "sip:301@pbx.example").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dial_the_engine_refuses_ends_the_call_as_failed() {
    let mut phone = Phone::start().await;
    let account = phone.account.clone();
    phone.rig.port.refuse_next(EngineError::Busy);
    let dialled = phone
        .run(
            "call_dial",
            json!({ "accountId": account, "target": "201" }),
        )
        .await;
    assert_eq!(dialled, Err(ErrorCode::Busy));
    assert!(phone.current().await.calls.is_empty());
    let entries = phone.history().await;
    let summary: Vec<_> = entries
        .iter()
        .map(|entry| (entry.kind, entry.reason.as_str()))
        .collect();
    assert_eq!(summary, [(HistoryKind::Outgoing, "failed")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_stops_by_itself_ends_every_call() {
    let mut phone = Phone::start().await;
    phone.dial("201").await;
    phone.ring(7, "sip:300@pbx.example").await;
    phone
        .rig
        .port
        .signal(EngineSignal::Stopped { requested: false });
    phone.wait(|state| state.calls.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_decline_rejects_with_486_and_a_plain_one_with_603() {
    let mut phone = Phone::start().await;
    for (engine_id, busy, status) in [(7, true, 486), (8, false, 603)] {
        let peer = format!("sip:30{engine_id}@pbx.example");
        let id = phone.ring(engine_id, &peer).await;
        assert_eq!(
            phone
                .run("call_decline", json!({ "callId": id, "busy": busy }))
                .await,
            Ok(json!(null))
        );
        assert_eq!(
            phone.ops().last(),
            Some(&CallOp::Reject {
                call: engine(engine_id),
                status
            })
        );
        phone.end(engine_id, EndReason::LocalReject);
        phone.wait(|state| state.calls.is_empty()).await;
    }
    assert_eq!(phone.ops().len(), 2);
}
