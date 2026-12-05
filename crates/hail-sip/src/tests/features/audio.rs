use super::audio_support::{
    Heard, audio_bench, engine_config, established, failures, files, hears, hears_within, named,
    switch, text,
};
use super::support::{QUIET, connect, engine_contact};
use crate::tests::peer::{Message, Peer};
use crate::tests::{block_on, exclusive, until};
use crate::*;

#[test]
fn each_role_moves_only_its_own_device_during_a_call() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, false).await;
        assert!(hears(&peer, Heard::Silence), "the default source plays");

        switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
        assert!(hears(&peer, Heard::Tone), "the new source is sent");
        assert!(!files.other_sink.exists());
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Playback).await,
            ("aufile".to_owned(), text(&files.sink))
        );

        switch(&bench.engine, AudioRole::Playback, named(&files.other_sink)).await;
        assert!(files.other_sink.is_file(), "the new sink is open");
        assert!(hears(&peer, Heard::Tone), "the source stays");
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Capture).await,
            ("aufile".to_owned(), text(&files.tone))
        );

        let ring = files.scratch.0.join("ring.wav");
        switch(&bench.engine, AudioRole::Ring, named(&ring)).await;
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Ring).await,
            ("aufile".to_owned(), text(&ring))
        );
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Capture).await.1,
            text(&files.tone)
        );
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Playback).await.1,
            text(&files.other_sink)
        );
        assert!(!ring.exists(), "the ring device is not opened by a call");

        assert!(failures(&mut bench).await.is_empty());
        assert!(established(&bench, call).await);
        peer.quiet(QUIET, |message| message.is("BYE"));
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_device_that_cannot_open_moves_the_call_to_the_default_without_dropping_it() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    let missing = files.scratch.0.join("unplugged.wav");
    let unwritable = files.scratch.0.join("absent").join("sink.wav");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, false).await;
        switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
        assert!(hears(&peer, Heard::Tone));

        switch(&bench.engine, AudioRole::Capture, named(&missing)).await;
        switch(&bench.engine, AudioRole::Playback, named(&unwritable)).await;
        assert_eq!(
            failures(&mut bench).await,
            vec![
                EngineEvent::AudioDeviceFailed {
                    call,
                    role: AudioRole::Capture,
                    using_default: true,
                },
                EngineEvent::AudioDeviceFailed {
                    call,
                    role: AudioRole::Playback,
                    using_default: true,
                },
            ]
        );
        assert!(hears(&peer, Heard::Silence), "the default source plays");
        assert!(established(&bench, call).await);
        peer.quiet(QUIET, |message| message.is("BYE"));

        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("the call was still up");
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_ringing_call_opens_the_devices_chosen_before_it_was_answered() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut caller = Peer::new("2002");
    block_on(async {
        let (engine, contact) = engine_contact(&bench.registrar);
        let from = caller.uri();
        caller.call_in(
            engine,
            &contact,
            "audio-before-answer@peer",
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

        switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
        switch(&bench.engine, AudioRole::Playback, named(&files.other_sink)).await;
        assert!(
            !hears_within(&caller, Heard::Tone, QUIET),
            "nothing is sent before the answer"
        );
        assert!(!files.other_sink.exists());

        bench
            .engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        caller.next(|message| message.answers("INVITE") && message.status() == Some(200));
        caller.request("ACK", Some(1), "", None);
        assert!(hears(&caller, Heard::Tone), "the chosen source is sent");
        assert!(files.other_sink.is_file(), "the chosen sink is open");
        assert!(failures(&mut bench).await.is_empty());
        bench.engine.shutdown().await;
    });
}

#[test]
fn audio_devices_are_checked_before_they_reach_the_engine() {
    let _guard = exclusive();
    let files = files();
    let bench = audio_bench(&files);
    block_on(async {
        for name in ["relative.wav", "/with space.wav", "/a,b.wav", ""] {
            assert!(
                matches!(
                    bench
                        .engine
                        .set_audio_device(AudioRole::Capture, &AudioDevice::Named(name.to_owned())),
                    Err(EngineError::InvalidConfig(_))
                ),
                "{name:?}"
            );
        }
        switch(&bench.engine, AudioRole::Playback, named(&files.other_sink)).await;
        switch(&bench.engine, AudioRole::Playback, AudioDevice::Default).await;
        switch(&bench.engine, AudioRole::Ring, AudioDevice::Default).await;
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Playback).await.1,
            text(&files.sink)
        );
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Ring).await.1,
            text(&files.sink)
        );
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Capture).await.1,
            text(&files.quiet)
        );
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_device_change_applies_even_when_nobody_waits_for_the_reply() {
    let _guard = exclusive();
    let files = files();
    let bench = audio_bench(&files);
    let (release, hold) = std::sync::mpsc::channel::<()>();
    block_on(async {
        bench
            .engine
            .submit_test(Box::new(move || {
                hold.recv().expect("the test releases the engine");
            }))
            .expect("queued");
        let reply = bench
            .engine
            .set_audio_device(AudioRole::Playback, &named(&files.other_sink))
            .expect("queued");
        drop(reply);
        release.send(()).expect("the engine is waiting");
        assert_eq!(
            engine_config(&bench.engine, AudioRole::Playback).await.1,
            text(&files.other_sink)
        );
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
fn a_call_the_peer_holds_sends_the_new_source_once_resumed() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, invite) = connect(&mut bench, &mut peer, false).await;
        assert!(hears(&peer, Heard::Silence));
        for (direction, held) in [("sendonly", true), ("sendrecv", false)] {
            reoffer(&mut peer, &invite, direction);
            until(&mut bench.events, |event| match event {
                EngineEvent::CallState { call: id, state } if *id == call => {
                    matches!(state, CallState::Held { .. }) == held
                }
                _ => false,
            })
            .await;
            if held {
                switch(&bench.engine, AudioRole::Capture, named(&files.tone)).await;
            }
        }
        assert!(hears(&peer, Heard::Tone), "the new source is sent");
        assert!(failures(&mut bench).await.is_empty());
        assert!(established(&bench, call).await);
        bench.engine.shutdown().await;
    });
}

#[cfg(target_os = "macos")]
#[test]
fn platform_device_names_fit_the_driver() {
    use crate::audio::PreparedAudio;

    let prepared = PreparedAudio::new(&AudioConfig::Platform).expect("platform audio");
    let longest = "a".repeat(127);
    for (name, accepted) in [
        ("MacBook Pro Microphone", true),
        ("Évolve 65, USB; \"Teams\"", true),
        (longest.as_str(), true),
        ("", false),
        ("line\nbreak", false),
        ("nul\0byte", false),
    ] {
        let outcome = prepared.device(AudioRole::Capture, &AudioDevice::Named(name.to_owned()));
        assert_eq!(outcome.is_ok(), accepted, "{name:?}");
    }
    assert_eq!(
        prepared.device(AudioRole::Ring, &AudioDevice::Named("a".repeat(128))),
        Err(EngineError::LimitExceeded(Limit::FieldLength))
    );
    assert_eq!(
        prepared
            .device(AudioRole::Ring, &AudioDevice::Default)
            .expect("default"),
        c"default".to_owned()
    );
}
