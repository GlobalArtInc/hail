use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use hail_sip::{
    CallId, CallState, EngineError, EngineEvent, Limit, SipEngine, StopReason, TerminationReason,
    Transport,
};

use crate::events::{
    call_state, established, incoming, next_event, register, terminated, termination, until,
};
use crate::support::{Lab, OWNER, block_on, exclusive, loud_samples};

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_outgoing_call_to_the_echo_test_carries_file_audio() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let call = engine
            .call(account, &lab.target("9196", Transport::Tls))
            .expect("queued")
            .await
            .expect("calling");
        let seen = until(
            &mut events,
            call_state(call, |state| established(state) || terminated(state)),
        )
        .await;
        let states: Vec<&CallState> = seen
            .iter()
            .filter_map(|event| match event {
                EngineEvent::CallState { call: id, state } if *id == call => Some(state),
                _ => None,
            })
            .collect();
        assert_eq!(states.first(), Some(&&CallState::Calling), "{seen:?}");
        assert_eq!(states.last(), Some(&&CallState::Established), "{seen:?}");
        assert!(
            states[1..states.len() - 1]
                .iter()
                .all(|state| matches!(state, CallState::Ringing | CallState::EarlyMedia))
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
        engine.hangup(call).expect("queued").await.expect("hung up");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::LocalHangup, None)
        );
        assert_eq!(
            engine.hangup(call).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        engine.shutdown().await;
    });
    let loud = loud_samples(&lab.sink());
    assert!(
        loud > 1_000,
        "the echoed tone did not come back ({loud} loud samples)"
    );
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_incoming_call_is_answered_and_ended_by_the_caller() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let caller = lab.sipp(&lab.scenario("call.xml"), "caller.csv", OWNER);
        let (call, peer) = incoming(&mut events, account).await;
        assert!(peer.contains("1002"), "{peer}");
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        let seen = until(&mut events, call_state(call, terminated)).await;
        let (reason, _) = termination(&seen, call);
        assert_eq!(reason, TerminationReason::RemoteHangup);
        caller.finish().unwrap_or_else(|report| panic!("{report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_incoming_call_is_answered_and_ended_locally() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_wait_bye.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        assert_eq!(
            engine.answer(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        engine.hangup(call).expect("queued").await.expect("hung up");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::LocalHangup, None)
        );
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the BYE did not reach the caller: {report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn incoming_calls_are_rejected_with_486_and_603() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        for status in [486, 603] {
            let caller = lab.sipp(&lab.fixture("uac_rejected.xml"), "caller.csv", OWNER);
            let (call, _) = incoming(&mut events, account).await;
            engine
                .reject(call, status)
                .expect("queued")
                .await
                .expect("rejected");
            let seen = until(&mut events, call_state(call, terminated)).await;
            assert_eq!(
                termination(&seen, call),
                (TerminationReason::LocalReject, Some(status))
            );
            caller
                .finish()
                .unwrap_or_else(|report| panic!("{status}: {report}"));
        }
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn shutdown_with_a_live_call_sends_bye_and_releases_everything() {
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
    let call = block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_wait_bye.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        engine.shutdown().await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::EngineStopped { .. })
        })
        .await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::EngineShutdown, None)
        );
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Requested
            })
        );
        assert_eq!(next_event(&mut events).await, None);
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the BYE did not reach the caller: {report}"));
        call
    });
    assert!(engine.is_stopped());
    assert_eq!(engine.hangup(call).err(), Some(EngineError::Stopped));
    assert_eq!(
        engine.register_account(lab.account(Transport::Tls)).err(),
        Some(EngineError::Stopped)
    );
    drop(engine);
    #[cfg(debug_assertions)]
    assert_eq!(blocks(), baseline);
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn parallel_calls_and_hangups_leave_the_engine_healthy() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    let engine = Arc::new(engine);
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let target = lab.target("9198", Transport::Tls);
        let tasks: Vec<_> = (0..20)
            .map(|_| {
                let engine = Arc::clone(&engine);
                let target = target.clone();
                tokio::spawn(async move {
                    let call = match engine.call(account, &target) {
                        Ok(reply) => reply.await,
                        Err(error) => Err(error),
                    };
                    match call {
                        Ok(call) => {
                            tokio::time::sleep(Duration::from_millis(1_500)).await;
                            engine
                                .hangup(call)
                                .expect("queued")
                                .await
                                .map(|()| Some(call))
                        }
                        Err(EngineError::LimitExceeded(Limit::Calls) | EngineError::Busy) => {
                            Ok(None)
                        }
                        Err(other) => Err(other),
                    }
                })
            })
            .collect();
        let mut placed = Vec::new();
        for task in tasks {
            if let Some(call) = task.await.expect("task").expect("call or hangup failed") {
                placed.push(call);
            }
        }
        assert!(!placed.is_empty());
        let mut pending: BTreeSet<CallId> = placed.iter().copied().collect();
        while !pending.is_empty() {
            match next_event(&mut events).await {
                Some(EngineEvent::CallState {
                    call,
                    state: CallState::Terminated { .. },
                }) => {
                    pending.remove(&call);
                }
                Some(_) => {}
                None => panic!("event stream ended with calls left: {pending:?}"),
            }
        }
        let check = engine
            .call(account, &lab.target("9196", Transport::Tls))
            .expect("queued")
            .await
            .expect("calling");
        until(
            &mut events,
            call_state(check, |state| established(state) || terminated(state)),
        )
        .await;
        engine
            .hangup(check)
            .expect("queued")
            .await
            .expect("hung up");
        let seen = until(&mut events, call_state(check, terminated)).await;
        assert_eq!(
            termination(&seen, check),
            (TerminationReason::LocalHangup, None)
        );
        engine.shutdown().await;
    });
}
