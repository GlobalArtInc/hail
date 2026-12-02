use std::sync::mpsc;
use std::time::Duration;

use super::support::{QUIET, TARGET, barrier, bench, connect};
#[cfg(debug_assertions)]
use super::support::{refer, requested};
use crate::runtime::Callback;
use crate::tests::peer::Peer;
use crate::tests::{Armed, block_on, exclusive, stopped, until};
#[cfg(debug_assertions)]
use crate::tests::{Seen, seen};
use crate::*;

#[test]
fn hold_dtmf_and_transfers_need_an_established_call() {
    let _guard = exclusive();
    let bench = bench(|_, _| {});
    let peer = Peer::new("2002");
    block_on(async {
        let call = bench
            .engine
            .call(bench.account, &peer.uri())
            .expect("queued")
            .await
            .expect("calling");
        let engine = &bench.engine;
        assert_eq!(
            engine.hold(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine.resume(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine.send_dtmf(call, "1", None).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine.transfer_blind(call, TARGET).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        let unknown = CallId(424_242);
        assert_eq!(
            engine.hold(unknown).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        assert_eq!(
            engine
                .transfer_attended(call, unknown)
                .expect("queued")
                .await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine
                .accept_transfer(TransferId(77))
                .expect("queued")
                .await,
            Err(EngineError::UnknownTransfer)
        );
        assert_eq!(
            engine
                .reject_transfer(TransferId(77), 603)
                .expect("queued")
                .await,
            Err(EngineError::UnknownTransfer)
        );
        assert!(matches!(
            engine.reject_transfer(TransferId(77), 200),
            Err(EngineError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.transfer_attended(call, call),
            Err(EngineError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.transfer_blind(call, "sip:30;03@192.0.2.10"),
            Err(EngineError::InvalidArgument(_))
        ));
        engine.shutdown().await;
    });
}

#[test]
fn cancelled_hold_dtmf_and_transfer_are_skipped_but_executed_ones_are_kept() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        let (release_tx, release_rx) = mpsc::channel::<()>();
        bench
            .engine
            .submit_test(Box::new(move || {
                release_rx
                    .recv_timeout(Duration::from_secs(20))
                    .expect("test releases the engine");
            }))
            .expect("stall queued");
        drop(bench.engine.hold(call).expect("queued"));
        drop(
            bench
                .engine
                .send_dtmf(call, "123", DtmfMode::SipInfo)
                .expect("queued"),
        );
        drop(bench.engine.transfer_blind(call, TARGET).expect("queued"));
        release_tx.send(()).expect("engine is stalled");
        barrier(&bench.engine).await;
        peer.quiet(QUIET, |message| {
            message.is("INVITE") || message.is("INFO") || message.is("REFER")
        });
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(!snapshot.calls[0].local_hold);

        let digits = bench
            .engine
            .send_dtmf(call, "4", DtmfMode::SipInfo)
            .expect("queued");
        barrier(&bench.engine).await;
        drop(digits);
        let info = peer.next(|message| message.is("INFO"));
        assert!(info.body().starts_with("Signal=4\r\n"), "{}", info.text);
        peer.reply(&info, 200, "OK", "", None);
        let hold = bench.engine.hold(call).expect("queued");
        barrier(&bench.engine).await;
        drop(hold);
        let reinvite = peer.next(|message| message.is("INVITE"));
        assert!(reinvite.body().contains("a=sendonly"));
        let answer = peer.sdp(&reinvite, "recvonly", true);
        peer.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(snapshot.calls[0].local_hold);
        bench.engine.shutdown().await;
    });
}

#[cfg(debug_assertions)]
#[test]
fn shutdown_or_drop_with_holds_transfers_and_queued_digits_releases_everything() {
    let _guard = exclusive();
    let blocks = || {
        let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
        hail_sip_sys::allocated_blocks(&lease).expect("libre statistics")
    };
    let baseline = blocks();
    for dropped in [false, true] {
        let mut bench = bench(|_, _| {});
        let mut held = Peer::new("2002");
        let mut transferor = Peer::new("3003");
        let (call, other) = block_on(async {
            let (call, _) = connect(&mut bench, &mut held, true).await;
            let (other, _) = connect(&mut bench, &mut transferor, true).await;
            bench
                .engine
                .hold(call)
                .expect("queued")
                .await
                .expect("held");
            let reinvite = held.next(|message| message.is("INVITE"));
            let answer = held.sdp(&reinvite, "recvonly", true);
            held.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
            bench
                .engine
                .send_dtmf(call, &"1".repeat(MAX_DTMF_DIGITS), DtmfMode::SipInfo)
                .expect("queued")
                .await
                .expect("digits queued");
            bench
                .engine
                .transfer_blind(call, TARGET)
                .expect("queued")
                .await
                .expect("referred");
            refer(&mut transferor, &format!("<{TARGET}>"));
            requested(&mut bench.events, other).await;
            (call, other)
        });
        let super::support::Bench {
            engine, mut events, ..
        } = bench;
        let reason = if dropped {
            drop(engine);
            StopReason::Dropped
        } else {
            block_on(engine.shutdown());
            StopReason::Requested
        };
        let ends: Vec<Seen> = block_on(until(&mut events, stopped))
            .iter()
            .map(seen)
            .filter(|event| matches!(event, Seen::Ended(..) | Seen::Stopped(_)))
            .collect();
        assert_eq!(
            ends,
            [
                Seen::Ended(call, TerminationReason::EngineShutdown, None),
                Seen::Ended(other, TerminationReason::EngineShutdown, None),
                Seen::Stopped(reason),
            ]
        );
    }
    assert_eq!(blocks(), baseline);
}

#[test]
fn a_panic_in_the_dtmf_timer_stops_the_engine() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        let armed = Armed::new(Callback::Dtmf);
        bench
            .engine
            .send_dtmf(call, "1", DtmfMode::SipInfo)
            .expect("queued")
            .await
            .expect("digits queued");
        let events = until(&mut bench.events, stopped).await;
        drop(armed);
        assert_eq!(
            events.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Fault
            })
        );
        bench.engine.shutdown().await;
    });
    assert!(bench.engine.thread_finished());
}
