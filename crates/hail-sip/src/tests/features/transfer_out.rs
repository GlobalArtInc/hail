use std::time::{Duration, Instant};

use super::support::{TARGET, bench, connect, ended, progress};
use crate::tests::peer::Peer;
use crate::tests::{Seen, block_on, exclusive, seen, until};
use crate::*;

#[test]
fn a_blind_transfer_reports_progress_and_ends_the_call_as_transferred() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .transfer_blind(call, TARGET)
            .expect("queued")
            .await
            .expect("referred");
        let refer = peer.next(|message| message.is("REFER"));
        assert!(
            refer
                .header("Refer-To")
                .is_some_and(|to| to.contains(TARGET)),
            "{}",
            refer.text
        );
        peer.reply(&refer, 202, "Accepted", "", None);
        peer.notify("100 Trying", false);
        peer.notify("200 OK", true);
        peer.until_seen(|message| message.is("BYE"));
        let events = until(&mut bench.events, ended(call)).await;
        assert_eq!(
            progress(&events, call),
            [TransferState::Trying, TransferState::Succeeded]
        );
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(call, TerminationReason::Transferred, None))
        );
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_failed_or_refused_transfer_keeps_the_call() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        for refused in [false, true] {
            bench
                .engine
                .transfer_blind(call, TARGET)
                .expect("queued")
                .await
                .expect("referred");
            let refer = peer.next(|message| message.is("REFER"));
            let expected = if refused {
                peer.reply(&refer, 403, "Forbidden", "", None);
                403
            } else {
                peer.reply(&refer, 202, "Accepted", "", None);
                peer.notify("486 Busy Here", true);
                486
            };
            let events = until(&mut bench.events, |event| {
                matches!(
                    event,
                    EngineEvent::TransferProgress {
                        state: TransferState::Failed { .. },
                        ..
                    }
                )
            })
            .await;
            assert_eq!(
                progress(&events, call),
                [
                    TransferState::Trying,
                    TransferState::Failed {
                        status: Some(expected)
                    }
                ]
            );
        }
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.calls.len(), 1);
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_attended_transfer_refers_with_replaces_for_the_consultation_call() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferee = Peer::new("2002");
    let mut target = Peer::new("3003");
    block_on(async {
        let (held, _) = connect(&mut bench, &mut transferee, true).await;
        let (consultation, invite) = connect(&mut bench, &mut target, true).await;
        bench
            .engine
            .transfer_attended(held, consultation)
            .expect("queued")
            .await
            .expect("referred");
        let refer = transferee.next(|message| message.is("REFER"));
        let refer_to = refer.header("Refer-To").unwrap_or_default();
        let call_id = invite.header("Call-ID").unwrap_or_default();
        let from = invite.header("From").unwrap_or_default();
        let engine_tag = from.split(";tag=").nth(1).unwrap_or_default();
        assert!(refer_to.contains(&target.uri()), "{refer_to}");
        assert!(
            refer_to.contains(&format!(
                "?Replaces={call_id}%3Bto-tag%3Dpeer3003%3Bfrom-tag%3D{engine_tag}>"
            )),
            "{refer_to}"
        );
        transferee.reply(&refer, 202, "Accepted", "", None);
        transferee.notify("200 OK", true);
        let events = until(&mut bench.events, ended(held)).await;
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(held, TerminationReason::Transferred, None))
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let calls: Vec<CallId> = snapshot.calls.iter().map(|call| call.call).collect();
        assert_eq!(calls, [consultation]);
        bench.engine.shutdown().await;
    });
}

fn failed(event: &EngineEvent) -> bool {
    matches!(
        event,
        EngineEvent::TransferProgress {
            state: TransferState::Failed { .. },
            ..
        }
    )
}

#[test]
fn a_transfer_without_an_outcome_fails_at_the_deadline_and_keeps_the_call() {
    let _guard = exclusive();
    let mut bench = bench(|engine, _| engine.transfer_outcome_timeout = Duration::from_secs(1));
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .transfer_blind(call, TARGET)
            .expect("queued")
            .await
            .expect("referred");
        let sent = Instant::now();
        assert_eq!(
            bench
                .engine
                .transfer_blind(call, TARGET)
                .expect("queued")
                .await,
            Err(EngineError::Busy)
        );
        peer.next(|message| message.is("REFER"));
        let events = until(&mut bench.events, failed).await;
        let waited = sent.elapsed();
        assert_eq!(
            progress(&events, call),
            [
                TransferState::Trying,
                TransferState::Failed { status: None }
            ]
        );
        assert!(
            (Duration::from_millis(900)..Duration::from_millis(2_600)).contains(&waited),
            "{waited:?}"
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.calls.len(), 1);
        assert_eq!(snapshot.calls[0].phase, CallPhase::Established);
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_outcome_after_the_deadline_is_reported_once_and_frees_the_call_for_a_new_transfer() {
    let _guard = exclusive();
    let mut bench = bench(|engine, _| engine.transfer_outcome_timeout = Duration::from_secs(1));
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        let mut events = Vec::new();
        for late in ["486 Busy Here", "200 OK"] {
            bench
                .engine
                .transfer_blind(call, TARGET)
                .expect("queued")
                .await
                .expect("referred");
            let refer = peer.next(|message| message.is("REFER"));
            peer.reply(&refer, 202, "Accepted", "", None);
            peer.notify("180 Ringing", false);
            events.extend(until(&mut bench.events, failed).await);
            assert_eq!(
                bench
                    .engine
                    .transfer_blind(call, TARGET)
                    .expect("queued")
                    .await,
                Err(EngineError::Busy)
            );
            peer.notify(late, true);
        }
        peer.until_seen(|message| message.is("BYE"));
        events.extend(until(&mut bench.events, ended(call)).await);
        assert_eq!(
            progress(&events, call),
            [
                TransferState::Trying,
                TransferState::Failed { status: None },
                TransferState::Trying,
                TransferState::Failed { status: None },
                TransferState::Succeeded
            ]
        );
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(call, TerminationReason::Transferred, None))
        );
        bench.engine.shutdown().await;
    });
}
