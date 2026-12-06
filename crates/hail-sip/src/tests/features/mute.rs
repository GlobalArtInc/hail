use std::time::{Duration, Instant};

use super::audio_support::{Files, Heard, files, hears, named, switch};
use super::support::{Bench, QUIET, barrier, bench, connect, engine_contact};
use crate::tests::peer::{Message, Peer};
use crate::tests::{block_on, exclusive, until};
use crate::*;

const PCMA: u8 = 8;
const MEDIA_WAIT: Duration = Duration::from_secs(5);
const RUN: usize = 5;

fn tone_bench(files: &Files) -> Bench {
    bench(|engine, _| {
        engine.audio = AudioConfig::Files {
            source: files.tone.clone(),
            sink: files.sink.clone(),
        };
    })
}

async fn set_mute(bench: &Bench, call: CallId, muted: bool) {
    bench
        .engine
        .set_mute(call, muted)
        .expect("queued")
        .await
        .expect("applied");
}

async fn mute_events(bench: &mut Bench) -> Vec<EngineEvent> {
    barrier(&bench.engine).await;
    let mut found = Vec::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(50), bench.events.recv()).await
    {
        if matches!(event, EngineEvent::MuteChanged { .. }) {
            found.push(event);
        }
    }
    found
}

async fn summary(bench: &Bench, call: CallId) -> CallSummary {
    let snapshot = bench
        .engine
        .snapshot()
        .expect("queued")
        .await
        .expect("snapshot");
    snapshot
        .calls
        .into_iter()
        .find(|summary| summary.call == call)
        .expect("the call is live")
}

fn changed(call: CallId, muted: bool) -> EngineEvent {
    EngineEvent::MuteChanged { call, muted }
}

fn pcma_offer(peer: &mut Peer, invite: &Message) -> String {
    let offer = peer.sdp(invite, "sendrecv", false);
    let pcma = offer
        .replace("RTP/AVP 0\r\n", "RTP/AVP 8\r\n")
        .replace("a=rtpmap:0 PCMU/8000", "a=rtpmap:8 PCMA/8000");
    assert_ne!(pcma, offer, "the offer names PCMU");
    pcma
}

fn hears_pcma(peer: &Peer, wanted: Heard) -> bool {
    let deadline = Instant::now() + MEDIA_WAIT;
    let mut buffer = [0u8; 2_048];
    let mut run = 0;
    while Instant::now() < deadline {
        let Ok(len) = peer.rtp.recv(&mut buffer) else {
            continue;
        };
        let packet = &buffer[..len];
        if len <= 12 || packet[1] & 0x7f != PCMA {
            continue;
        }
        let header = 12 + 4 * usize::from(packet[0] & 0x0f);
        let Some(payload) = packet.get(header..).filter(|payload| !payload.is_empty()) else {
            continue;
        };
        let heard = if payload.iter().all(|byte| *byte == 0xd5 || *byte == 0x55) {
            Heard::Silence
        } else {
            Heard::Tone
        };
        run = if heard == wanted { run + 1 } else { 0 };
        if run >= RUN {
            return true;
        }
    }
    false
}

#[test]
fn muting_silences_the_outgoing_audio_until_unmuted_and_repeats_are_harmless() {
    let _guard = exclusive();
    let files = files();
    let mut bench = tone_bench(&files);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, false).await;
        assert!(hears(&peer, Heard::Tone), "the source is sent");
        assert!(!summary(&bench, call).await.muted);

        set_mute(&bench, call, true).await;
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, true)]);
        assert!(hears(&peer, Heard::Silence), "a muted call sends silence");
        assert!(summary(&bench, call).await.muted);

        set_mute(&bench, call, true).await;
        assert!(mute_events(&mut bench).await.is_empty());
        switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
        assert!(
            hears(&peer, Heard::Silence),
            "a restarted source stays muted"
        );

        let (release, held) = std::sync::mpsc::channel::<()>();
        bench
            .engine
            .submit_test(Box::new(move || {
                held.recv().expect("the test releases the engine");
            }))
            .expect("queued");
        drop(bench.engine.set_mute(call, false).expect("queued"));
        release.send(()).expect("the engine is waiting");
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, false)]);
        assert!(hears(&peer, Heard::Tone), "a dropped reply still applies");
        set_mute(&bench, call, true).await;
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, true)]);

        set_mute(&bench, call, false).await;
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, false)]);
        assert!(hears(&peer, Heard::Tone), "unmuting sends the source again");
        assert!(!summary(&bench, call).await.muted);

        set_mute(&bench, call, false).await;
        assert!(mute_events(&mut bench).await.is_empty());
        bench.engine.shutdown().await;
    });
}

#[test]
fn mute_leaves_hold_and_dtmf_alone_and_survives_hold_and_resume() {
    let _guard = exclusive();
    let files = files();
    let mut bench = tone_bench(&files);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        set_mute(&bench, call, true).await;
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, true)]);
        peer.quiet(QUIET, |message| message.is("INVITE"));
        let muted = summary(&bench, call).await;
        assert!(muted.muted && !muted.local_hold && !muted.remote_hold);
        assert_eq!(muted.phase, CallPhase::Established);

        bench
            .engine
            .send_dtmf(call, "47", DtmfMode::Rfc4733)
            .expect("queued")
            .await
            .expect("digits queued");
        assert_eq!(peer.telephone_events(2), vec!['4', '7']);

        for (hold, direction, answer) in [
            (true, "a=sendonly", "recvonly"),
            (false, "a=sendrecv", "sendrecv"),
        ] {
            let reply = if hold {
                bench.engine.hold(call)
            } else {
                bench.engine.resume(call)
            };
            reply.expect("queued").await.expect("offer sent");
            let offer = peer.next(|message| message.is("INVITE"));
            assert!(offer.body().contains(direction), "{}", offer.text);
            let sdp = peer.sdp(&offer, answer, true);
            peer.reply(&offer, 200, "OK", "", Some(("application/sdp", &sdp)));
            peer.next(|message| message.is("ACK"));
            let seen = until(&mut bench.events, |event| {
                matches!(event, EngineEvent::CallState { call: id, state }
                    if *id == call && matches!(state, CallState::Held { .. }) == hold)
            })
            .await;
            assert!(
                !seen
                    .iter()
                    .any(|event| matches!(event, EngineEvent::MuteChanged { .. })),
                "{seen:?}"
            );
            if !hold {
                assert!(
                    hears(&peer, Heard::Silence),
                    "resuming keeps the call muted"
                );
            }
            let state = summary(&bench, call).await;
            assert!(state.muted, "hold = {hold}");
            assert_eq!(state.local_hold, hold);
        }

        set_mute(&bench, call, false).await;
        peer.quiet(QUIET, |message| message.is("INVITE"));
        assert!(!summary(&bench, call).await.local_hold);
        assert!(
            hears(&peer, Heard::Tone),
            "unmuting after resume sends the source"
        );
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, false)]);
        bench.engine.shutdown().await;
    });
}

#[test]
fn mute_survives_a_reinvite_that_changes_the_codec() {
    let _guard = exclusive();
    let files = files();
    let mut bench = tone_bench(&files);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, invite) = connect(&mut bench, &mut peer, false).await;
        set_mute(&bench, call, true).await;
        assert!(hears(&peer, Heard::Silence));

        let offer = pcma_offer(&mut peer, &invite);
        let cseq = peer.request("INVITE", None, "", Some(("application/sdp", &offer)));
        let ok = peer.next(|message| message.answers("INVITE") && message.status() == Some(200));
        assert!(ok.body().contains("PCMA/8000"), "{}", ok.text);
        peer.request("ACK", Some(cseq), "", None);

        assert!(
            hears_pcma(&peer, Heard::Silence),
            "the new codec sends silence"
        );
        assert!(summary(&bench, call).await.muted);
        set_mute(&bench, call, false).await;
        assert!(
            hears_pcma(&peer, Heard::Tone),
            "the new codec sends the source"
        );
        assert_eq!(
            mute_events(&mut bench).await,
            vec![changed(call, true), changed(call, false)]
        );
        bench.engine.shutdown().await;
    });
}

#[test]
fn mute_ends_with_its_call_and_the_next_call_starts_unmuted() {
    let _guard = exclusive();
    let files = files();
    let mut bench = tone_bench(&files);
    let mut first = Peer::new("2002");
    let mut second = Peer::new("2003");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut first, false).await;
        set_mute(&bench, call, true).await;
        assert_eq!(mute_events(&mut bench).await, vec![changed(call, true)]);
        assert!(hears(&first, Heard::Silence));
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        assert_eq!(
            bench.engine.set_mute(call, false).expect("queued").await,
            Err(EngineError::UnknownCall)
        );

        let (next, _) = connect(&mut bench, &mut second, false).await;
        assert_ne!(next, call);
        assert!(hears(&second, Heard::Tone), "the next call is not muted");
        assert!(!summary(&bench, next).await.muted);
        assert!(mute_events(&mut bench).await.is_empty());
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_incoming_call_muted_before_the_answer_starts_silent() {
    let _guard = exclusive();
    let files = files();
    let mut bench = tone_bench(&files);
    let mut caller = Peer::new("2002");
    block_on(async {
        let (engine, contact) = engine_contact(&bench.registrar);
        let from = caller.uri();
        caller.call_in(
            engine,
            &contact,
            "muted-before-answer@peer",
            &from,
            "peer2002",
        );
        let seen = until(&mut bench.events, |event| {
            matches!(event, EngineEvent::IncomingCall { .. })
        })
        .await;
        let Some(EngineEvent::IncomingCall { call, .. }) = seen.last().cloned() else {
            panic!("{seen:?}");
        };
        set_mute(&bench, call, true).await;
        bench
            .engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        caller.next(|message| message.answers("INVITE") && message.status() == Some(200));
        caller.request("ACK", Some(1), "", None);
        assert!(hears(&caller, Heard::Silence), "the answer starts muted");
        set_mute(&bench, call, false).await;
        assert!(hears(&caller, Heard::Tone));
        bench.engine.shutdown().await;
    });
}

#[test]
fn mute_needs_a_live_call_and_a_running_engine() {
    let _guard = exclusive();
    let files = files();
    let bench = tone_bench(&files);
    block_on(async {
        assert_eq!(
            bench
                .engine
                .set_mute(CallId(u64::MAX), true)
                .expect("queued")
                .await,
            Err(EngineError::UnknownCall)
        );
        bench.engine.shutdown().await;
    });
    assert_eq!(
        bench.engine.set_mute(CallId(1), true).map(|_| ()),
        Err(EngineError::Stopped)
    );
}
