use std::time::{Duration, Instant};

use hail_sip::{
    EngineError, EngineEvent, MAX_PENDING_TRANSFERS, SipEngine, TerminationReason, TransferState,
    Transport,
};

use crate::events::{
    call_state, change_hold, connect, declined, established, incoming, next_event, register,
    requests, terminated, termination, transfer_progress, until,
};
use crate::support::{FAR_END, Lab, OWNER, block_on, exclusive};

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn a_blind_transfer_through_asterisk_ends_the_call_as_transferred() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_long_call.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        engine
            .transfer_blind(call, &lab.target(FAR_END, Transport::Tls))
            .expect("queued")
            .await
            .expect("referred");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            transfer_progress(&seen, call),
            [TransferState::Trying, TransferState::Succeeded],
            "{seen:?}"
        );
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::Transferred, None)
        );
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the transferred caller failed: {report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn an_attended_transfer_through_asterisk_replaces_the_consultation_call() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_long_call.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        change_hold(&engine, call, true).await;
        let (consultation, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9198", Transport::Tls),
        )
        .await;
        engine
            .transfer_attended(call, consultation)
            .expect("queued")
            .await
            .expect("referred");
        let mut seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            transfer_progress(&seen, call),
            [TransferState::Trying, TransferState::Succeeded],
            "{seen:?}"
        );
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::Transferred, None)
        );
        if !seen.iter().any(call_state(consultation, terminated)) {
            seen = until(&mut events, call_state(consultation, terminated)).await;
        }
        let (reason, _) = termination(&seen, consultation);
        assert_eq!(reason, TerminationReason::RemoteHangup);
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the transferred caller failed: {report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn an_incoming_refer_from_sipp_is_accepted_and_the_target_is_called() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", 1, &[("target", &target)]);
        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { .. })
        })
        .await;
        let found = requests(&seen);
        let [(asked, id, ref requested)] = found[..] else {
            panic!("{seen:?}");
        };
        assert_eq!((asked, requested.as_str()), (call, target.as_str()));
        let replacement = engine
            .accept_transfer(id)
            .expect("queued")
            .await
            .expect("calling the target");
        assert_eq!(
            engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert!(
            seen.iter().any(call_state(replacement, established)),
            "{seen:?}"
        );
        assert_eq!(
            transfer_progress(&seen, call).last(),
            Some(&TransferState::Succeeded),
            "{seen:?}"
        );
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::Transferred, None)
        );
        let trace = far.complete();
        assert!(trace.contains("message/sipfrag"), "{trace}");
        assert!(trace.contains("Subscription-State: terminated"), "{trace}");
        engine
            .hangup(replacement)
            .expect("queued")
            .await
            .expect("hung up");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn an_incoming_refer_is_declined_on_request_and_after_the_timeout() {
    let _guard = exclusive();
    let lab = Lab::new();
    let mut config = lab.trusted();
    config.transfer_request_timeout = Duration::from_secs(2);
    let (engine, mut events) = SipEngine::start(config).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", 2, &[("target", &target)]);

        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { .. })
        })
        .await;
        let [(_, id, _)] = requests(&seen)[..] else {
            panic!("{seen:?}");
        };
        engine
            .reject_transfer(id, 603)
            .expect("queued")
            .await
            .expect("declined");
        assert_eq!(
            engine.reject_transfer(id, 603).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        engine.hangup(call).expect("queued").await.expect("hung up");

        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { .. })
        })
        .await;
        let [(_, id, _)] = requests(&seen)[..] else {
            panic!("{seen:?}");
        };
        let asked = Instant::now();
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferProgress { call: c, state, .. } if *c == call && declined(state))
        })
        .await;
        let waited = asked.elapsed();
        assert!(
            (Duration::from_millis(1_800)..Duration::from_secs(4)).contains(&waited),
            "{waited:?} {seen:?}"
        );
        assert_eq!(
            engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        engine.hangup(call).expect("queued").await.expect("hung up");
        let trace = far.complete();
        assert_eq!(trace.matches("SIP/2.0 603 Decline").count(), 2, "{trace}");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn a_refer_flood_from_five_calls_leaves_four_requests_pending() {
    let _guard = exclusive();
    let lab = Lab::new();
    let mut config = lab.trusted();
    config.transfer_request_timeout = Duration::from_secs(5);
    let (engine, mut events) = SipEngine::start(config).expect("engine start");
    let flood = MAX_PENDING_TRANSFERS + 1;
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", flood, &[("target", &target)]);
        let mut log = Vec::new();
        let mut calls = Vec::new();
        for _ in 0..flood {
            let (call, seen) = connect(&engine, &mut events, account, &far.uri).await;
            log.extend(seen);
            calls.push(call);
        }
        while requests(&log).len() < MAX_PENDING_TRANSFERS {
            log.extend(next_event(&mut events).await);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        assert_eq!(snapshot.transfer_requests.len(), MAX_PENDING_TRANSFERS);
        let declined_count = |log: &[EngineEvent]| {
            calls
                .iter()
                .filter(|call| transfer_progress(log, **call).iter().any(declined))
                .count()
        };
        while declined_count(&log) < MAX_PENDING_TRANSFERS {
            log.extend(next_event(&mut events).await);
        }
        assert_eq!(requests(&log).len(), MAX_PENDING_TRANSFERS, "{log:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        for call in calls {
            engine.hangup(call).expect("queued").await.expect("hung up");
        }
        let trace = far.complete();
        assert_eq!(
            trace.matches("SIP/2.0 503 Service Unavailable").count(),
            1,
            "{trace}"
        );
        assert_eq!(
            trace.matches("SIP/2.0 603 Decline").count(),
            MAX_PENDING_TRANSFERS,
            "{trace}"
        );
        engine.shutdown().await;
    });
}
