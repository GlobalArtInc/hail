use super::audio_support::answered;
use super::audio_support::{
    Files, Heard, audio_bench, device_failures, established, failed, failures, files, hears, named,
    reoffer, switch,
};
use super::support::{Bench, engine_contact};
use crate::tests::peer::{Message, Peer};
use crate::tests::{block_on, exclusive, until};
use crate::*;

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
        assert!(
            failures(&mut bench).await.is_empty(),
            "nothing is opened while the call rings"
        );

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
        choose_source_while_held(&mut bench, &mut peer, &files, call, &invite).await;
    });
}

#[test]
fn a_source_chosen_while_held_keeps_the_player_on_the_default_it_started_on() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    let unwritable = files.scratch.0.join("absent").join("sink.wav");
    block_on(async {
        switch(&bench.engine, AudioRole::Playback, named(&unwritable)).await;
        let (call, invite, seen) = answered(&mut bench, &mut peer, "sendrecv").await;
        assert_eq!(
            device_failures(&seen),
            vec![failed(call, AudioRole::Playback)],
            "{seen:?}"
        );
        choose_source_while_held(&mut bench, &mut peer, &files, call, &invite).await;
    });
}

async fn choose_source_while_held(
    bench: &mut Bench,
    peer: &mut Peer,
    files: &Files,
    call: CallId,
    invite: &Message,
) {
    reoffer(peer, invite, "sendonly");
    until(&mut bench.events, |event| {
        matches!(event, EngineEvent::CallState { call: id, state: CallState::Held { .. } } if *id == call)
    })
    .await;
    switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
    std::fs::remove_file(&files.sink).expect("the default sink was open");

    reoffer(peer, invite, "inactive");
    reoffer(peer, invite, "sendrecv");
    let resumed = until(&mut bench.events, |event| {
        matches!(event, EngineEvent::CallState { call: id, state } if *id == call && !matches!(state, CallState::Held { .. }))
    })
    .await;
    assert!(device_failures(&resumed).is_empty(), "{resumed:?}");
    assert!(
        files.sink.is_file(),
        "the player came back on the default sink"
    );
    assert!(hears(peer, Heard::Tone), "the chosen source is sent");
    assert!(failures(bench).await.is_empty());
    assert!(established(bench, call).await);
    bench.engine.shutdown().await;
}
