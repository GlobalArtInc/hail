use super::audio_support::{
    Heard, audio_bench, established, failures, files, hears, named, switch,
};
use super::support::engine_contact;
use crate::tests::peer::{Message, Peer};
use crate::tests::{block_on, exclusive, until};
use crate::*;

fn device_failures(seen: &[EngineEvent]) -> Vec<EngineEvent> {
    seen.iter()
        .filter(|event| matches!(event, EngineEvent::AudioDeviceFailed { .. }))
        .cloned()
        .collect()
}

fn failed(call: CallId, role: AudioRole) -> EngineEvent {
    EngineEvent::AudioDeviceFailed {
        call,
        role,
        using_default: true,
    }
}

#[test]
fn a_new_call_whose_devices_cannot_open_starts_on_the_defaults() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    let missing = files.scratch.0.join("unplugged.wav");
    let unwritable = files.scratch.0.join("absent").join("sink.wav");
    block_on(async {
        switch(&bench.engine, AudioRole::Capture, named(&missing)).await;
        switch(&bench.engine, AudioRole::Playback, named(&unwritable)).await;
        assert!(!files.sink.exists());

        let call = bench
            .engine
            .call(bench.account, &peer.uri())
            .expect("queued")
            .await
            .expect("calling");
        let invite = peer.next(|message| message.is("INVITE"));
        peer.answer(&invite, "sendrecv", false);
        peer.next(|message| message.is("ACK"));
        let seen = until(&mut bench.events, |event| {
            matches!(event, EngineEvent::CallState { call: id, state }
                if *id == call && matches!(state, CallState::Established | CallState::Terminated { .. }))
        })
        .await;
        assert_eq!(
            device_failures(&seen),
            vec![
                failed(call, AudioRole::Capture),
                failed(call, AudioRole::Playback)
            ],
            "{seen:?}"
        );
        assert!(hears(&peer, Heard::Silence), "the default source plays");
        assert!(files.sink.is_file(), "the default sink is open");
        assert!(established(&bench, call).await);
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_answered_call_whose_source_cannot_open_starts_on_the_default() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut caller = Peer::new("2002");
    let missing = files.scratch.0.join("unplugged.wav");
    block_on(async {
        switch(&bench.engine, AudioRole::Capture, named(&missing)).await;
        let (engine, contact) = engine_contact(&bench.registrar);
        let from = caller.uri();
        caller.call_in(engine, &contact, "audio-start@peer", &from, "peer2002");
        let seen = until(&mut bench.events, |event| {
            matches!(event, EngineEvent::IncomingCall { .. })
        })
        .await;
        let Some(EngineEvent::IncomingCall { call, .. }) = seen.last().cloned() else {
            panic!("{seen:?}");
        };

        bench
            .engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        caller.next(|message| message.answers("INVITE") && message.status() == Some(200));
        caller.request("ACK", Some(1), "", None);
        assert!(hears(&caller, Heard::Silence), "the default source plays");
        assert_eq!(
            failures(&mut bench).await,
            vec![failed(call, AudioRole::Capture)]
        );
        assert!(established(&bench, call).await);
        bench.engine.shutdown().await;
    });
}

fn reoffer(peer: &mut Peer, invite: &Message, direction: &str) {
    let offer = peer.sdp(invite, direction, false);
    let cseq = peer.request("INVITE", None, "", Some(("application/sdp", &offer)));
    peer.next(|message| message.answers("INVITE") && message.status() == Some(200));
    peer.request("ACK", Some(cseq), "", None);
}

#[test]
fn a_source_chosen_while_held_keeps_the_player_on_its_own_device() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    let unwritable = files.scratch.0.join("absent").join("sink.wav");
    block_on(async {
        let (call, invite) = super::support::connect(&mut bench, &mut peer, false).await;
        switch(&bench.engine, AudioRole::Playback, named(&unwritable)).await;
        assert_eq!(
            failures(&mut bench).await,
            vec![failed(call, AudioRole::Playback)]
        );

        reoffer(&mut peer, &invite, "sendonly");
        until(&mut bench.events, |event| {
            matches!(event, EngineEvent::CallState { call: id, state: CallState::Held { .. } } if *id == call)
        })
        .await;
        switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
        std::fs::remove_file(&files.sink).expect("the default sink was open");

        reoffer(&mut peer, &invite, "inactive");
        reoffer(&mut peer, &invite, "sendrecv");
        until(&mut bench.events, |event| {
            matches!(event, EngineEvent::CallState { call: id, state } if *id == call && !matches!(state, CallState::Held { .. }))
        })
        .await;
        assert!(
            files.sink.is_file(),
            "the player came back on the default sink"
        );
        assert!(hears(&peer, Heard::Tone), "the chosen source is sent");
        assert!(failures(&mut bench).await.is_empty());
        assert!(established(&bench, call).await);
        bench.engine.shutdown().await;
    });
}
