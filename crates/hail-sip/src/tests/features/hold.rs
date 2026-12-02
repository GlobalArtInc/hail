use std::time::Duration;

use super::support::{QUIET, bench, connect, ended};
use crate::tests::peer::{Message, Peer};
use crate::tests::{Seen, block_on, exclusive, next_event, seen, until};
use crate::*;

fn hold_state(call: CallId) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::CallState { call: id, state: CallState::Held { .. } | CallState::Established } if *id == call)
}

fn accept(peer: &mut Peer, offer: &Message, direction: &str) {
    let answer = peer.sdp(offer, direction, true);
    peer.reply(offer, 200, "OK", "", Some(("application/sdp", &answer)));
    peer.next(|message| message.is("ACK"));
}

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
            Err(EngineError::Busy)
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

#[test]
fn a_hold_or_resume_the_peer_refuses_is_rolled_back_and_reported() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    let held = CallState::Held {
        local: true,
        remote: false,
    };
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        for (hold, before, after, restored) in [
            (true, held.clone(), CallState::Established, "a=sendrecv"),
            (false, CallState::Established, held.clone(), "a=sendonly"),
        ] {
            let reply = if hold {
                bench.engine.hold(call)
            } else {
                bench.engine.resume(call)
            };
            reply.expect("queued").await.expect("offer sent");
            let offer = peer.next(|message| message.is("INVITE"));
            peer.reply(&offer, 488, "Not Acceptable Here", "", None);
            let seen = until(&mut bench.events, hold_state(call)).await;
            assert_eq!(
                seen.last(),
                Some(&EngineEvent::CallState {
                    call,
                    state: before
                })
            );
            let seen = until(&mut bench.events, hold_state(call)).await;
            assert_eq!(
                seen.last(),
                Some(&EngineEvent::CallState {
                    call,
                    state: after.clone()
                })
            );
            let restore = peer.next(|message| message.is("INVITE"));
            assert!(restore.body().contains(restored), "{}", restore.text);
            accept(
                &mut peer,
                &restore,
                if hold { "sendrecv" } else { "recvonly" },
            );
            let snapshot = bench
                .engine
                .snapshot()
                .expect("queued")
                .await
                .expect("snapshot");
            assert_eq!(snapshot.calls[0].local_hold, !hold);
            if hold {
                bench
                    .engine
                    .hold(call)
                    .expect("queued")
                    .await
                    .expect("held");
                let offer = peer.next(|message| message.is("INVITE"));
                assert!(offer.body().contains("a=sendonly"), "{}", offer.text);
                accept(&mut peer, &offer, "recvonly");
                let seen = until(&mut bench.events, hold_state(call)).await;
                assert_eq!(
                    seen.last(),
                    Some(&EngineEvent::CallState {
                        call,
                        state: held.clone()
                    })
                );
            }
        }
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_unanswered_hold_ends_the_call_when_the_transaction_times_out() {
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
            .expect("offer sent");
        peer.next(|message| message.is("INVITE"));
        let events = tokio::time::timeout(
            Duration::from_secs(45),
            until_quietly(&mut bench.events, ended(call)),
        )
        .await
        .expect("the call ends once the re-INVITE times out");
        let states: Vec<&EngineEvent> = events
            .iter()
            .filter(|event| matches!(event, EngineEvent::CallState { call: id, .. } if *id == call))
            .collect();
        assert_eq!(states.len(), 2, "{events:?}");
        assert_eq!(
            states[0],
            &EngineEvent::CallState {
                call,
                state: CallState::Held {
                    local: true,
                    remote: false
                }
            }
        );
        assert_eq!(
            seen(states[1]),
            Seen::Ended(call, TerminationReason::Network, None)
        );
        bench.engine.shutdown().await;
    });
}

async fn until_quietly(
    events: &mut EventStream,
    wanted: impl Fn(&EngineEvent) -> bool,
) -> Vec<EngineEvent> {
    let mut seen = Vec::new();
    while let Some(event) = events.recv().await {
        let done = wanted(&event);
        seen.push(event);
        if done {
            break;
        }
    }
    seen
}
