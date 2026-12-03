use std::time::{Duration, Instant};

use super::support::{TARGET, bench, connect, ended, progress, refer, requested, sipfrag};
use crate::tests::peer::Peer;
use crate::tests::{Seen, block_on, exclusive, seen, stopped, until};
use crate::*;

#[test]
fn an_accepted_incoming_transfer_calls_the_target_and_ends_the_original() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferor = Peer::new("2002");
    let mut target = Peer::new("3003");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        refer(&mut transferor, &format!("<{}>", target.uri()));
        let (id, requested_target) = requested(&mut bench.events, call).await;
        assert_eq!(requested_target, target.uri());
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.transfer_requests.len(), 1);
        assert_eq!(snapshot.transfer_requests[0].id, id);
        assert_eq!(snapshot.transfer_requests[0].call, call);

        let replacement = bench
            .engine
            .accept_transfer(id)
            .expect("queued")
            .await
            .expect("calling the target");
        assert_eq!(
            bench.engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let invite = target.next(|message| message.is("INVITE"));
        target.reply(&invite, 180, "Ringing", "", None);
        transferor.until_seen(sipfrag("180"));
        target.answer(&invite, "sendrecv", true);
        target.next(|message| message.is("ACK"));
        let done = transferor.until_seen(sipfrag("200"));
        assert!(
            done.header("Subscription-State")
                .is_some_and(|state| state.starts_with("terminated")),
            "{}",
            done.text
        );
        transferor.until_seen(|message| message.is("BYE"));
        let events = until(&mut bench.events, ended(call)).await;
        assert_eq!(
            progress(&events, call),
            [TransferState::Ringing, TransferState::Succeeded]
        );
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(call, TerminationReason::Transferred, None))
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let calls: Vec<CallId> = snapshot.calls.iter().map(|call| call.call).collect();
        assert_eq!(calls, [replacement]);
        assert!(snapshot.transfer_requests.is_empty());
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_incoming_transfer_is_declined_on_request_or_after_the_timeout() {
    let _guard = exclusive();
    let mut bench = bench(|engine, _| engine.transfer_request_timeout = Duration::from_secs(1));
    let mut transferor = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        refer(&mut transferor, &format!("<{TARGET}>"));
        let (id, _) = requested(&mut bench.events, call).await;
        bench
            .engine
            .reject_transfer(id, 603)
            .expect("queued")
            .await
            .expect("declined");
        let declined = transferor.until_seen(sipfrag("603"));
        assert!(
            declined
                .header("Subscription-State")
                .is_some_and(|state| state.starts_with("terminated"))
        );
        assert_eq!(
            bench.engine.reject_transfer(id, 603).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );

        refer(&mut transferor, &format!("<{TARGET}>"));
        let (id, _) = requested(&mut bench.events, call).await;
        let asked = Instant::now();
        let events = until(&mut bench.events, |event| {
            matches!(event, EngineEvent::TransferProgress { .. })
        })
        .await;
        let waited = asked.elapsed();
        assert_eq!(
            progress(&events, call),
            [TransferState::Failed { status: Some(603) }]
        );
        assert!(
            events.contains(&EngineEvent::TransferRequestWithdrawn { call, id }),
            "{events:?}"
        );
        assert!(
            (Duration::from_millis(900)..Duration::from_millis(2_600)).contains(&waited),
            "{waited:?}"
        );
        transferor.until_seen(sipfrag("603"));
        assert_eq!(
            bench.engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.calls.len(), 1);
        assert!(snapshot.transfer_requests.is_empty());
        bench.engine.shutdown().await;
    });
}

fn withdrawn(id: TransferId) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::TransferRequestWithdrawn { id: gone, .. } if *gone == id)
}

#[test]
fn a_pending_request_is_withdrawn_when_a_newer_refer_replaces_it_or_its_call_ends() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferor = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        refer(&mut transferor, &format!("<{TARGET}>"));
        let (first, _) = requested(&mut bench.events, call).await;
        refer(&mut transferor, &format!("<{TARGET}>"));
        let events = until(&mut bench.events, withdrawn(first)).await;
        assert_eq!(
            events.last(),
            Some(&EngineEvent::TransferRequestWithdrawn { call, id: first })
        );
        let (second, _) = requested(&mut bench.events, call).await;

        transferor.request("BYE", None, "", None);
        transferor.next(|message| message.answers("BYE"));
        let events = until(&mut bench.events, ended(call)).await;
        assert!(events.iter().any(withdrawn(second)), "{events:?}");
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(snapshot.transfer_requests.is_empty());
        assert_eq!(
            bench.engine.accept_transfer(second).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        bench.engine.shutdown().await;
        let rest = until(&mut bench.events, stopped).await;
        assert!(
            !rest.iter().any(|event| match event {
                EngineEvent::TransferRequestWithdrawn { call: id, .. }
                | EngineEvent::TransferProgress { call: id, .. }
                | EngineEvent::CallState { call: id, .. } => *id == call,
                _ => false,
            }),
            "{rest:?}"
        );
    });
}
