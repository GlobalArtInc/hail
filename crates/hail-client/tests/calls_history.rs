mod support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_client::engine::{CallView, EngineAccount, EngineSignal, ViewPhase};
use hail_client::wire::{CallMediaWire, CallPhaseWire};
use hail_core::call_model::{EndReason, EngineCall, EngineCallState};
use hail_core::history::{HistoryAccount, HistoryKind};
use serde_json::json;

use support::calls::{Phone, call};

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_call_is_recorded_once_with_its_direction_reason_and_duration() {
    let mut phone = Phone::start().await;
    let placed = phone.dial("201").await;
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| call(state, &placed).is_some_and(|call| call.answered_at_ms.is_some()))
        .await;
    phone.clock.advance(Duration::from_secs(42));
    phone.end(101, EndReason::RemoteHangup);
    phone.end(101, EndReason::RemoteHangup);
    phone.wait(|state| state.calls.is_empty()).await;

    let missed = phone.ring(7, "sip:300@pbx.example").await;
    phone.end(7, EndReason::RemoteHangup);
    phone.wait(|state| call(state, &missed).is_none()).await;
    let declined = phone.ring(8, "sip:301@pbx.example").await;
    assert_eq!(phone.on("call_decline", &declined).await, Ok(json!(null)));
    phone.end(8, EndReason::LocalReject);
    phone.wait(|state| state.calls.is_empty()).await;
    phone
        .rig
        .port
        .signal(EngineSignal::Stopped { requested: false });
    phone.flush().await;

    let account = HistoryAccount::manual(&phone.account);
    let mut entries = phone.history().await;
    entries.sort_by_key(|entry| entry.call_id);
    let summary: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.call_id,
                entry.kind,
                entry.reason.as_str(),
                entry.peer.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                1,
                HistoryKind::Outgoing,
                "remote_hangup",
                "sip:201@pbx.example"
            ),
            (
                2,
                HistoryKind::Missed,
                "remote_hangup",
                "sip:300@pbx.example"
            ),
            (
                3,
                HistoryKind::Rejected,
                "local_reject",
                "sip:301@pbx.example"
            ),
        ]
    );
    assert!(entries.iter().all(|entry| entry.account == account));
    assert_eq!(entries[0].duration, Duration::from_secs(42));
    assert!(entries[0].connected);
    assert_eq!(entries[1].duration, Duration::ZERO);
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_events_bring_the_calls_in_line_with_the_engine() {
    let mut phone = Phone::start().await;
    let lost = phone.dial("201").await;
    phone.state(101, EngineCallState::Established);
    phone
        .wait(|state| {
            call(state, &lost).is_some_and(|call| call.phase == CallPhaseWire::Established)
        })
        .await;
    let held = phone.ring(7, "sip:300@pbx.example").await;
    assert_eq!(phone.on("call_answer", &held).await, Ok(json!(null)));
    let line = EngineAccount(phone.line.get());
    let view = |call: u64, phase: ViewPhase, peer: &str, local_hold: bool| CallView {
        call: EngineCall::new(call),
        account: line,
        phase,
        peer: peer.to_owned(),
        local_hold,
        remote_hold: false,
        muted: local_hold,
    };
    *phone.rig.port.calls.lock().unwrap() = vec![
        view(7, ViewPhase::Established, "sip:300@pbx.example", true),
        view(9, ViewPhase::Incoming, "sip:302@pbx.example", false),
    ];
    let before = phone.rig.port.snapshots.load(Ordering::SeqCst);
    phone.rig.port.signal(EngineSignal::Skipped { count: 12 });
    let state = phone
        .wait(|state| {
            call(state, &lost).is_none()
                && state
                    .calls
                    .iter()
                    .any(|call| call.peer == "sip:302@pbx.example")
        })
        .await;
    assert_eq!(phone.rig.port.snapshots.load(Ordering::SeqCst), before + 1);
    let answered = call(&state, &held).unwrap();
    assert_eq!(answered.phase, CallPhaseWire::Established);
    assert_eq!(answered.media, CallMediaWire::Held);
    assert!(answered.muted);
    let adopted = state
        .calls
        .iter()
        .find(|call| call.peer == "sip:302@pbx.example")
        .unwrap();
    assert_eq!(adopted.phase, CallPhaseWire::Incoming);
    assert_eq!(adopted.account_id, phone.account);
    let entries = phone.history().await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, HistoryKind::Outgoing);
}
