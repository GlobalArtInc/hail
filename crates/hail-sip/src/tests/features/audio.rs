use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::support::{Bench, QUIET, barrier, bench, connect, engine_contact};
use crate::runtime::configured;
use crate::tests::peer::Peer;
use crate::tests::{Scratch, block_on, exclusive, until};
use crate::*;

const TONE: i16 = 8_000;
const SOURCE_SECONDS: u32 = 30;
const MEDIA_WAIT: Duration = Duration::from_secs(5);
const RUN: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    Silence,
    Tone,
}

struct Files {
    scratch: Scratch,
    quiet: PathBuf,
    tone: PathBuf,
    sink: PathBuf,
    other_sink: PathBuf,
}

fn files() -> Files {
    let scratch = Scratch::new();
    let quiet = scratch.0.join("quiet.wav");
    let tone = scratch.0.join("tone.wav");
    write_source(&quiet, 0);
    write_source(&tone, TONE);
    Files {
        sink: scratch.0.join("sink.wav"),
        other_sink: scratch.0.join("other-sink.wav"),
        quiet,
        tone,
        scratch,
    }
}

fn write_source(path: &Path, sample: i16) {
    let samples = 8_000 * SOURCE_SECONDS;
    let data_len = samples * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for _ in 0..samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, wav).expect("write source");
}

fn audio_bench(files: &Files) -> Bench {
    bench(|engine, _| {
        engine.audio = AudioConfig::Files {
            source: files.quiet.clone(),
            sink: files.sink.clone(),
        };
    })
}

fn named(path: &Path) -> AudioDevice {
    AudioDevice::Named(path.to_str().expect("UTF-8 path").to_owned())
}

fn text(path: &Path) -> String {
    path.to_str().expect("UTF-8 path").to_owned()
}

fn classify(packet: &[u8]) -> Option<Heard> {
    if packet.len() <= 12 || packet[1] & 0x7f != 0 {
        return None;
    }
    let header = 12 + 4 * usize::from(packet[0] & 0x0f);
    let payload = packet.get(header..).filter(|payload| !payload.is_empty())?;
    if payload.iter().all(|byte| *byte == 0xff || *byte == 0x7f) {
        Some(Heard::Silence)
    } else {
        Some(Heard::Tone)
    }
}

fn hears(peer: &Peer, wanted: Heard) -> bool {
    hears_within(peer, wanted, MEDIA_WAIT)
}

fn hears_within(peer: &Peer, wanted: Heard, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    let mut buffer = [0u8; 2_048];
    let mut run = 0;
    while Instant::now() < deadline {
        let Ok(len) = peer.rtp.recv(&mut buffer) else {
            continue;
        };
        match classify(&buffer[..len]) {
            Some(heard) if heard == wanted => run += 1,
            Some(_) => run = 0,
            None => {}
        }
        if run >= RUN {
            return true;
        }
    }
    false
}

async fn switch(engine: &SipEngine, role: AudioRole, device: AudioDevice) {
    engine
        .set_audio_device(role, &device)
        .expect("queued")
        .await
        .expect("applied");
}

async fn engine_config(engine: &SipEngine, role: AudioRole) -> (String, String) {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    engine
        .submit_test(Box::new(move || {
            sender.send(configured(role)).expect("test is waiting");
        }))
        .expect("queued");
    receiver.await.expect("the engine read its configuration")
}

async fn established(bench: &Bench, call: CallId) -> bool {
    let snapshot = bench
        .engine
        .snapshot()
        .expect("queued")
        .await
        .expect("snapshot");
    snapshot
        .calls
        .iter()
        .any(|summary| summary.call == call && summary.phase == CallPhase::Established)
}

async fn failures(bench: &mut Bench) -> Vec<EngineEvent> {
    barrier(&bench.engine).await;
    let mut found = Vec::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(50), bench.events.recv()).await
    {
        if matches!(event, EngineEvent::AudioDeviceFailed { .. }) {
            found.push(event);
        }
    }
    found
}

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
