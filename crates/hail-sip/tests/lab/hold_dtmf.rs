use std::sync::Arc;
use std::time::Duration;

use hail_sip::{
    CallState, DtmfMode, EngineError, EngineEvent, SipEngine, TerminationReason, Transport,
};

use crate::events::{
    call_state, change_hold, connect, established, held, next_event, register, terminated,
    termination, until,
};
use crate::support::{Lab, block_on, exclusive};

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn hold_resume_and_dtmf_reach_a_sipp_far_end_and_come_back() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let far = lab.sipp_uas("uas_hold_dtmf.xml", 1, &[]);
        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        change_hold(&engine, call, true).await;
        until(&mut events, held(call, true, false)).await;
        change_hold(&engine, call, false).await;
        until(&mut events, call_state(call, established)).await;
        engine
            .send_dtmf(call, "5", DtmfMode::SipInfo)
            .expect("queued")
            .await
            .expect("digits queued");
        let seen = until(
            &mut events,
            |event| matches!(event, EngineEvent::DtmfReceived { call: id, .. } if *id == call),
        )
        .await;
        let remote_hold = seen
            .iter()
            .position(held(call, false, true))
            .unwrap_or_else(|| panic!("no remote hold in {seen:?}"));
        assert!(
            seen[remote_hold..]
                .iter()
                .any(call_state(call, established)),
            "{seen:?}"
        );
        assert!(
            matches!(
                seen.last(),
                Some(EngineEvent::DtmfReceived { digit: '9', .. })
            ),
            "{seen:?}"
        );
        engine.hangup(call).expect("queued").await.expect("hung up");
        let trace = far.complete();
        assert!(trace.contains("a=sendonly"), "{trace}");
        assert!(trace.contains("Signal=5"), "{trace}");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn dtmf_in_every_mode_is_echoed_back_by_asterisk() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let (call, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9196", Transport::Tls),
        )
        .await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        for (digits, mode) in [
            ("12", DtmfMode::Rfc4733),
            ("34", DtmfMode::SipInfo),
            ("56", DtmfMode::Auto),
        ] {
            engine
                .send_dtmf(call, digits, mode)
                .expect("queued")
                .await
                .expect("digits queued");
            let mut echoed = String::new();
            while echoed.len() < digits.len() {
                match next_event(&mut events).await {
                    Some(EngineEvent::DtmfReceived {
                        call: id, digit, ..
                    }) if id == call => {
                        echoed.push(digit);
                    }
                    Some(EngineEvent::CallState {
                        state: CallState::Terminated { .. },
                        ..
                    }) => panic!("the echo call ended while waiting for {digits} ({mode:?})"),
                    Some(_) => {}
                    None => panic!("event stream ended"),
                }
            }
            assert_eq!(echoed, digits, "{mode:?}");
        }
        engine.hangup(call).expect("queued").await.expect("hung up");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn twenty_parallel_hold_and_resume_requests_leave_the_call_consistent() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    let engine = Arc::new(engine);
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let (call, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9198", Transport::Tls),
        )
        .await;
        let tasks: Vec<_> = (0..20u64)
            .map(|n| {
                let engine = Arc::clone(&engine);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(n * 30)).await;
                    let reply = if n % 2 == 0 {
                        engine.hold(call)
                    } else {
                        engine.resume(call)
                    };
                    match reply {
                        Ok(reply) => reply.await,
                        Err(error) => Err(error),
                    }
                })
            })
            .collect();
        let mut applied = 0;
        for task in tasks {
            match task.await.expect("task") {
                Ok(()) => applied += 1,
                Err(EngineError::InvalidState | EngineError::Busy) => {}
                Err(other) => panic!("{other}"),
            }
        }
        assert!(applied >= 1);
        change_hold(&engine, call, false).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        let summary = snapshot
            .calls
            .iter()
            .find(|summary| summary.call == call)
            .expect("the call survived");
        assert!(!summary.local_hold && !summary.remote_hold, "{summary:?}");
        change_hold(&engine, call, true).await;
        engine.hangup(call).expect("queued").await.expect("hung up");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::LocalHangup, None)
        );
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn shutdown_with_a_held_call_a_pending_transfer_and_queued_digits_releases_everything() {
    let _guard = exclusive();
    let lab = Lab::new();
    #[cfg(debug_assertions)]
    let blocks = || {
        let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
        hail_sip_sys::allocated_blocks(&lease)
    };
    #[cfg(debug_assertions)]
    let baseline = blocks();

    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let (held_call, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9198", Transport::Udp),
        )
        .await;
        change_hold(&engine, held_call, true).await;
        engine
            .send_dtmf(held_call, &"1".repeat(32), DtmfMode::SipInfo)
            .expect("queued")
            .await
            .expect("digits queued");
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", 1, &[("target", &target)]);
        let (referred, _) = connect(&engine, &mut events, account, &far.uri).await;
        until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { call, .. } if *call == referred)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        engine.shutdown().await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::EngineStopped { .. })
        })
        .await;
        for call in [held_call, referred] {
            assert_eq!(
                termination(&seen, call),
                (TerminationReason::EngineShutdown, None)
            );
        }
        let (_, trace) = far.trace();
        let notified = trace
            .find("SIP/2.0 487 Request Terminated")
            .unwrap_or_else(|| panic!("no final NOTIFY: {trace}"));
        assert!(trace[notified..].contains("BYE sip:"), "{trace}");
    });
    drop(engine);
    #[cfg(debug_assertions)]
    assert_eq!(blocks(), baseline);
}
