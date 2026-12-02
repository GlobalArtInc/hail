use super::support::{QUIET, bench, connect};
use crate::tests::peer::Peer;
use crate::tests::{block_on, exclusive, next_event, until};
use crate::*;

#[test]
fn hold_and_resume_send_reinvites_and_repeating_them_is_harmless() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .hold(call)
            .expect("queued")
            .await
            .expect("held");
        let reinvite = peer.next(|message| message.is("INVITE"));
        assert!(reinvite.body().contains("a=sendonly"), "{}", reinvite.text);
        assert_eq!(
            bench.engine.resume(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        let answer = peer.sdp(&reinvite, "recvonly", true);
        peer.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
        peer.next(|message| message.is("ACK"));
        let seen = until(&mut bench.events, |event| {
            matches!(
                event,
                EngineEvent::CallState {
                    state: CallState::Held { .. },
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::CallState {
                call,
                state: CallState::Held {
                    local: true,
                    remote: false
                }
            })
        );
        bench
            .engine
            .hold(call)
            .expect("queued")
            .await
            .expect("held again");
        peer.quiet(QUIET, |message| message.is("INVITE"));
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(snapshot.calls[0].local_hold && !snapshot.calls[0].remote_hold);
        assert_eq!(snapshot.calls[0].phase, CallPhase::Established);

        bench
            .engine
            .resume(call)
            .expect("queued")
            .await
            .expect("resumed");
        let reinvite = peer.next(|message| message.is("INVITE"));
        assert!(reinvite.body().contains("a=sendrecv"), "{}", reinvite.text);
        let answer = peer.sdp(&reinvite, "sendrecv", true);
        peer.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
        peer.next(|message| message.is("ACK"));
        let next = next_event(&mut bench.events).await;
        assert_eq!(
            next,
            Some(EngineEvent::CallState {
                call,
                state: CallState::Established
            })
        );
        bench
            .engine
            .resume(call)
            .expect("queued")
            .await
            .expect("resumed again");
        peer.quiet(QUIET, |message| message.is("INVITE"));
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_remote_hold_is_reported_until_the_peer_resumes() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, invite) = connect(&mut bench, &mut peer, true).await;
        for (direction, answer, state) in [
            (
                "sendonly",
                "a=recvonly",
                CallState::Held {
                    local: false,
                    remote: true,
                },
            ),
            ("sendrecv", "a=sendrecv", CallState::Established),
        ] {
            let offer = peer.sdp(&invite, direction, true);
            let cseq = peer.request("INVITE", None, "", Some(("application/sdp", &offer)));
            let ok =
                peer.next(|message| message.answers("INVITE") && message.status() == Some(200));
            assert!(ok.body().contains(answer), "{}", ok.text);
            peer.request("ACK", Some(cseq), "", None);
            let seen = until(
                &mut bench.events,
                |event| matches!(event, EngineEvent::CallState { call: id, .. } if *id == call),
            )
            .await;
            assert_eq!(seen.last(), Some(&EngineEvent::CallState { call, state }));
            let snapshot = bench
                .engine
                .snapshot()
                .expect("queued")
                .await
                .expect("snapshot");
            assert_eq!(snapshot.calls[0].remote_hold, direction == "sendonly");
            assert!(!snapshot.calls[0].local_hold);
        }
        bench.engine.shutdown().await;
    });
}
