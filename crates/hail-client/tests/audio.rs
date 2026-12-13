mod support;

use std::sync::Arc;
use std::time::Duration;

use hail_client::wire::{AudioWire, Mirror};
use hail_client::{Client, ErrorCode, Subscription};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use hail_sip::{AudioDevice, AudioRole, EngineError};
use serde_json::{Value, json};

use support::{QUIET, Rig, TempDir, WAIT, request, settled, until};

fn select(role: &str, device: &str) -> hail_client::Request {
    request(json!({ "cmd": "audio_select", "args": { "role": role, "device": device } }))
}

fn routes_to(rig: &Rig, route: &(AudioRole, AudioDevice)) -> usize {
    rig.port
        .routes
        .lock()
        .unwrap()
        .iter()
        .filter(|sent| *sent == route)
        .count()
}

async fn routed(rig: &Rig, route: (AudioRole, AudioDevice), at_least: usize) {
    tokio::time::timeout(WAIT, async {
        while routes_to(rig, &route) < at_least {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{route:?} did not reach the engine {at_least} times"));
}

fn choices(audio: &AudioWire) -> [&str; 3] {
    [
        audio.capture.choice.as_str(),
        audio.playback.choice.as_str(),
        audio.ring.choice.as_str(),
    ]
}

async fn ready(rig: &Rig) -> (Client, Subscription, Mirror) {
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    (client, stream, mirror)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ring_device_is_chosen_apart_from_playback_and_switches_while_running() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut stream, mut mirror) = ready(&rig).await;
    let headset = AudioDevice::Named("Headset".to_owned());
    routed(&rig, (AudioRole::Ring, AudioDevice::Default), 1).await;
    let ring_default = routes_to(&rig, &(AudioRole::Ring, AudioDevice::Default));

    assert_eq!(
        client.execute(select("ring", "headset")).await,
        Ok(Value::Null)
    );
    let state = until(&mut stream, &mut mirror, |state| {
        state.audio.ring.active.as_deref() == Some("headset")
    })
    .await;
    assert_eq!(choices(&state.audio), ["default", "default", "headset"]);
    assert_eq!(state.audio.playback.active.as_deref(), Some("speakers"));
    routed(&rig, (AudioRole::Ring, headset.clone()), 1).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(routes_to(&rig, &(AudioRole::Playback, headset.clone())), 0);

    assert_eq!(
        client.execute(select("playback", "headset")).await,
        Ok(Value::Null)
    );
    routed(&rig, (AudioRole::Playback, headset.clone()), 1).await;
    assert_eq!(
        client.execute(select("ring", "default")).await,
        Ok(Value::Null)
    );
    let state = until(&mut stream, &mut mirror, |state| {
        state.audio.ring.choice == "default"
    })
    .await;
    assert_eq!(choices(&state.audio), ["default", "headset", "default"]);
    routed(
        &rig,
        (AudioRole::Ring, AudioDevice::Default),
        ring_default + 1,
    )
    .await;
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_outside_the_current_list_of_its_role_is_not_found() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut stream, _mirror) = ready(&rig).await;
    for (role, device) in [
        ("capture", "speakers"),
        ("playback", "mic"),
        ("ring", "mic"),
        ("ring", "gone"),
        ("capture", "Headset"),
        ("playback", ""),
    ] {
        assert_eq!(
            client.execute(select(role, device)).await,
            Err(ErrorCode::NotFound),
            "{role} {device}"
        );
    }
    assert_eq!(support::quiet(&mut stream).await, None);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_audio_session_change_reaches_the_engine_in_order_and_answers_null() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, _stream, _mirror) = ready(&rig).await;
    for active in [true, false, true] {
        let change = request(json!({ "cmd": "audio_session", "args": { "active": active } }));
        assert_eq!(client.execute(change).await, Ok(Value::Null), "{active}");
    }
    assert_eq!(
        *rig.port.audio_sessions.lock().unwrap(),
        [true, false, true]
    );
    client.shutdown().await;
}

fn session_change(active: bool) -> hail_client::Request {
    request(json!({ "cmd": "audio_session", "args": { "active": active } }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_engine_is_asked_the_audio_session_change_five_times_at_most() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, _stream, _mirror) = ready(&rig).await;
    rig.port
        .audio_refusals
        .lock()
        .unwrap()
        .push_back(EngineError::Busy);
    assert_eq!(client.execute(session_change(true)).await, Ok(Value::Null));
    assert_eq!(*rig.port.audio_sessions.lock().unwrap(), [true, true]);
    rig.port
        .audio_refusals
        .lock()
        .unwrap()
        .extend((0..5).map(|_| EngineError::Busy));
    assert_eq!(
        client.execute(session_change(false)).await,
        Err(ErrorCode::Busy)
    );
    assert_eq!(rig.port.audio_sessions.lock().unwrap().len(), 7);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_audio_session_change_without_a_running_engine_answers_null() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, _stream, _mirror) = ready(&rig).await;
    rig.port
        .audio_refusals
        .lock()
        .unwrap()
        .push_back(EngineError::Stopped);
    assert_eq!(client.execute(session_change(false)).await, Ok(Value::Null));
    assert_eq!(*rig.port.audio_sessions.lock().unwrap(), [false]);
    client.shutdown().await;
}
