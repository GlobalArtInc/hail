use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::support::{Bench, barrier, bench};
use crate::runtime::configured;
use crate::tests::Scratch;
use crate::tests::peer::{Message, Peer};
use crate::tests::until;
use crate::*;

const TONE: i16 = 8_000;
const SOURCE_SECONDS: u32 = 30;
const MEDIA_WAIT: Duration = Duration::from_secs(5);
const RUN: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard {
    Silence,
    Tone,
}

pub(crate) struct Files {
    pub(crate) scratch: Scratch,
    pub(crate) quiet: PathBuf,
    pub(crate) tone: PathBuf,
    pub(crate) sink: PathBuf,
    pub(crate) other_sink: PathBuf,
}

pub(crate) fn files() -> Files {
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

pub(crate) fn write_source(path: &Path, sample: i16) {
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

pub(crate) fn audio_bench(files: &Files) -> Bench {
    bench(|engine, _| {
        engine.audio = AudioConfig::Files {
            source: files.quiet.clone(),
            sink: files.sink.clone(),
        };
    })
}

pub(crate) fn named(path: &Path) -> AudioDevice {
    AudioDevice::Named(path.to_str().expect("UTF-8 path").to_owned())
}

pub(crate) fn text(path: &Path) -> String {
    path.to_str().expect("UTF-8 path").to_owned()
}

pub(crate) fn classify(packet: &[u8]) -> Option<Heard> {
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

pub(crate) fn hears(peer: &Peer, wanted: Heard) -> bool {
    hears_within(peer, wanted, MEDIA_WAIT)
}

pub(crate) fn hears_within(peer: &Peer, wanted: Heard, wait: Duration) -> bool {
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

pub(crate) async fn switch(engine: &SipEngine, role: AudioRole, device: AudioDevice) {
    engine
        .set_audio_device(role, &device)
        .expect("queued")
        .await
        .expect("applied");
}

pub(crate) async fn engine_config(engine: &SipEngine, role: AudioRole) -> (String, String) {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    engine
        .submit_test(Box::new(move || {
            sender.send(configured(role)).expect("test is waiting");
        }))
        .expect("queued");
    receiver.await.expect("the engine read its configuration")
}

pub(crate) async fn established(bench: &Bench, call: CallId) -> bool {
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

pub(crate) async fn failures(bench: &mut Bench) -> Vec<EngineEvent> {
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

pub(crate) fn device_failures(seen: &[EngineEvent]) -> Vec<EngineEvent> {
    seen.iter()
        .filter(|event| matches!(event, EngineEvent::AudioDeviceFailed { .. }))
        .cloned()
        .collect()
}

pub(crate) fn failed(call: CallId, role: AudioRole) -> EngineEvent {
    EngineEvent::AudioDeviceFailed {
        call,
        role,
        using_default: true,
    }
}

pub(crate) fn reoffer(peer: &mut Peer, invite: &Message, direction: &str) {
    let offer = peer.sdp(invite, direction, false);
    let cseq = peer.request("INVITE", None, "", Some(("application/sdp", &offer)));
    peer.next(|message| message.answers("INVITE") && message.status() == Some(200));
    peer.request("ACK", Some(cseq), "", None);
}

pub(crate) async fn answered(
    bench: &mut Bench,
    peer: &mut Peer,
    direction: &str,
) -> (CallId, Message, Vec<EngineEvent>) {
    let call = bench
        .engine
        .call(bench.account, &peer.uri())
        .expect("queued")
        .await
        .expect("calling");
    let invite = peer.next(|message| message.is("INVITE"));
    peer.answer(&invite, direction, false);
    peer.next(|message| message.is("ACK"));
    let seen = until(&mut bench.events, |event| {
        matches!(event, EngineEvent::CallState { call: id, state }
            if *id == call && !matches!(state, CallState::Calling | CallState::Ringing | CallState::EarlyMedia))
    })
    .await;
    (call, invite, seen)
}
