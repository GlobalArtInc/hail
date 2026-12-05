#![cfg(target_os = "macos")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::TempDir;
use hail_core::audio::{
    AudioRole, AudioRouteSink, DeviceChoice, RouteError, RouteTarget, platform_backend,
};
use hail_core::{Core, CoreConfig, CoreEvent};
use hail_sip::{
    AccountConfig, AudioDevice, CallState, EngineConfig, EngineError, EngineEvent, Secret,
    SipEngine, SrtpMode, Transport,
};

const UNPLUG_WAIT: Duration = Duration::from_secs(60);
const KEEP_TALKING: Duration = Duration::from_secs(15);
const SETTLE: Duration = Duration::from_secs(1);

struct EngineSink(Arc<SipEngine>);

impl AudioRouteSink for EngineSink {
    fn route(&self, role: AudioRole, target: &RouteTarget) -> Result<(), RouteError> {
        let role = match role {
            AudioRole::Capture => hail_sip::AudioRole::Capture,
            AudioRole::Playback => hail_sip::AudioRole::Playback,
            _ => hail_sip::AudioRole::Ring,
        };
        let device = match target {
            RouteTarget::Device { name } => AudioDevice::Named(name.clone()),
            _ => AudioDevice::Default,
        };
        match self.0.set_audio_device(role, &device) {
            Ok(reply) => {
                drop(reply);
                Ok(())
            }
            Err(EngineError::Busy) => Err(RouteError::Busy),
            Err(EngineError::Stopped) => Err(RouteError::Stopped),
            Err(_) => Err(RouteError::Rejected),
        }
    }
}

fn setting(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} for this manual check"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "manual: needs a headset, a SIP account in HAIL_MANUAL_SIP_* and a person who unplugs the headset mid-call"]
async fn unplugging_the_headset_mid_call_keeps_the_call_on_the_default_device() {
    let headset = setting("HAIL_MANUAL_HEADSET");
    let mut account = AccountConfig::new(
        setting("HAIL_MANUAL_SIP_AOR"),
        Secret::new(setting("HAIL_MANUAL_SIP_PASSWORD")),
    );
    if std::env::var("HAIL_MANUAL_SIP_UDP").is_ok() {
        account.transport = Transport::Udp;
        account.srtp = SrtpMode::Off;
    }
    let target = setting("HAIL_MANUAL_SIP_TARGET");

    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut core_events = core.subscribe().unwrap();
    let (engine, mut engine_events) = SipEngine::start(EngineConfig::default()).unwrap();
    let engine = Arc::new(engine);
    let devices = core
        .start_audio(
            platform_backend().unwrap(),
            Arc::new(EngineSink(Arc::clone(&engine))),
        )
        .unwrap();
    tokio::time::sleep(SETTLE).await;
    let snapshot = devices.snapshot();
    for (role, listed) in [
        (AudioRole::Capture, &snapshot.inputs),
        (AudioRole::Playback, &snapshot.outputs),
    ] {
        let found = listed
            .iter()
            .find(|device| device.name.contains(&headset))
            .unwrap_or_else(|| panic!("no {headset} among {listed:?}"));
        devices
            .select(role, DeviceChoice::Device(found.id.clone()))
            .unwrap();
    }

    let account = engine.register_account(account).unwrap().await.unwrap();
    let call = engine.call(account, &target).unwrap().await.unwrap();
    loop {
        match engine_events.recv().await {
            Some(EngineEvent::CallState {
                call: id,
                state: CallState::Established,
            }) if id == call => break,
            Some(EngineEvent::CallState {
                call: id,
                state: state @ CallState::Terminated { .. },
            }) if id == call => panic!("the call did not connect: {state:?}"),
            Some(_) => {}
            None => panic!("the engine stopped"),
        }
    }
    eprintln!("talking through {headset}; unplug it within {UNPLUG_WAIT:?}");
    tokio::time::timeout(UNPLUG_WAIT, async {
        loop {
            if let Some(CoreEvent::AudioRouteChanged { .. }) = core_events.recv().await {
                let snapshot = devices.snapshot();
                if snapshot.capture.fallback || snapshot.playback.fallback {
                    return;
                }
            }
        }
    })
    .await
    .expect("the headset was not unplugged");
    eprintln!("moved to the default device; keep listening for {KEEP_TALKING:?}");

    let dropped = tokio::time::timeout(KEEP_TALKING, async {
        loop {
            match engine_events.recv().await {
                Some(EngineEvent::CallState {
                    call: id,
                    state: state @ CallState::Terminated { .. },
                }) if id == call => return state,
                Some(event) => eprintln!("{event:?}"),
                None => return CallState::Calling,
            }
        }
    })
    .await;
    assert!(dropped.is_err(), "the call ended: {dropped:?}");
    engine.hangup(call).unwrap().await.unwrap();
    engine.shutdown().await;
    drop(devices);
    core.shutdown().await.unwrap();
}
