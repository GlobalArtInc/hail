use std::sync::mpsc;
use std::time::Duration;

use super::support::{QUIET, TARGET, barrier, bench, connect, progress, refer, requested, sipfrag};
use crate::tests::peer::Peer;
use crate::tests::{block_on, exclusive, until};
use crate::*;

#[test]
fn a_cancelled_accept_is_skipped_but_a_cancelled_reject_still_runs() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut kept = Peer::new("2002");
    let mut declined = Peer::new("2003");
    let mut target = Peer::new("3003");
    block_on(async {
        let (kept_call, _) = connect(&mut bench, &mut kept, true).await;
        let (declined_call, _) = connect(&mut bench, &mut declined, true).await;
        refer(&mut kept, &format!("<{}>", target.uri()));
        let (kept_id, _) = requested(&mut bench.events, kept_call).await;
        refer(&mut declined, &format!("<{TARGET}>"));
        let (declined_id, _) = requested(&mut bench.events, declined_call).await;

        let (release_tx, release_rx) = mpsc::channel::<()>();
        bench
            .engine
            .submit_test(Box::new(move || {
                release_rx
                    .recv_timeout(Duration::from_secs(20))
                    .expect("test releases the engine");
            }))
            .expect("stall queued");
        drop(bench.engine.accept_transfer(kept_id).expect("queued"));
        drop(
            bench
                .engine
                .reject_transfer(declined_id, 603)
                .expect("queued"),
        );
        release_tx.send(()).expect("engine is stalled");
        barrier(&bench.engine).await;

        declined.until_seen(sipfrag("603"));
        target.quiet(QUIET, |message| message.is("INVITE"));
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let pending: Vec<TransferId> = snapshot
            .transfer_requests
            .iter()
            .map(|request| request.id)
            .collect();
        assert_eq!(pending, [kept_id]);
        assert_eq!(snapshot.calls.len(), 2);
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_replacement_call_that_ends_without_a_status_is_reported_as_503() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferor = Peer::new("2002");
    let mut target = Peer::new("3003");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        refer(&mut transferor, &format!("<{}>", target.uri()));
        let (id, _) = requested(&mut bench.events, call).await;
        let replacement = bench
            .engine
            .accept_transfer(id)
            .expect("queued")
            .await
            .expect("calling the target");
        target.next(|message| message.is("INVITE"));
        bench
            .engine
            .hangup(replacement)
            .expect("queued")
            .await
            .expect("hung up");
        let events = until(
            &mut bench.events,
            |event| matches!(event, EngineEvent::TransferProgress { call: id, .. } if *id == call),
        )
        .await;
        assert_eq!(
            progress(&events, call),
            [TransferState::Failed { status: Some(503) }]
        );
        let failed = transferor.until_seen(sipfrag("503"));
        assert!(
            failed
                .header("Subscription-State")
                .is_some_and(|state| state.starts_with("terminated")),
            "{}",
            failed.text
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let calls: Vec<CallId> = snapshot.calls.iter().map(|call| call.call).collect();
        assert_eq!(calls, [call]);
        bench.engine.shutdown().await;
    });
}
