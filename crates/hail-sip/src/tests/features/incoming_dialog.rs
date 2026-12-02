use std::time::Duration;

use super::support::{QUIET, bench, engine_contact, sipfrag};
use crate::tests::peer::Peer;
use crate::tests::{Seen, block_on, exclusive, seen, until};
use crate::*;

async fn incoming(events: &mut EventStream) -> CallId {
    let seen = until(events, |event| {
        matches!(event, EngineEvent::IncomingCall { .. })
    })
    .await;
    match seen.last() {
        Some(EngineEvent::IncomingCall { call, .. }) => *call,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refer_in_the_early_dialog_leaves_the_call_ringing_and_unanswerable() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut caller = Peer::new("2002");
    block_on(async {
        let (engine, contact) = engine_contact(&bench.registrar);
        let from = caller.uri();
        caller.call_in(engine, &contact, "early-refer@peer", &from, "peer2002");
        let call = incoming(&mut bench.events).await;
        caller.request(
            "REFER",
            None,
            "Refer-To: <sip:3003@192.0.2.10:5070>\r\n",
            None,
        );
        let response = caller.next(|message| message.answers("REFER"));
        assert_eq!(response.status(), Some(202), "{}", response.text);
        caller.until_seen(sipfrag("403"));
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.calls[0].phase, CallPhase::Incoming);
        assert!(snapshot.transfer_requests.is_empty());
        let answered = tokio::time::timeout(
            Duration::from_secs(2),
            bench.engine.answer(call).expect("queued"),
        )
        .await
        .expect("answer returns at once");
        assert_eq!(
            answered,
            Err(EngineError::Sip {
                operation: Operation::Answer,
                code: libc::EINVAL
            })
        );
        caller.quiet(QUIET, |message| {
            message.answers("INVITE") && message.status() == Some(200)
        });
        bench
            .engine
            .reject(call, 486)
            .expect("queued")
            .await
            .expect("rejected");
        let rejected =
            caller.next(|message| message.answers("INVITE") && message.status() >= Some(300));
        assert_eq!(rejected.status(), Some(486), "{}", rejected.text);
        let events = until(&mut bench.events, |event| {
            matches!(seen(event), Seen::Ended(..))
        })
        .await;
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(call, TerminationReason::LocalReject, Some(486)))
        );
        bench.engine.shutdown().await;
    });
}
