use std::path::Path;
use std::time::Duration;

use hail_sip::{AudioDevice, AudioRole, CallPhase, EngineEvent, SipEngine, Transport};

use crate::events::{call_state, established, register, terminated, until};
use crate::support::{Lab, block_on, exclusive, loud_samples};

const LISTEN: Duration = Duration::from_secs(3);

fn named(path: &Path) -> AudioDevice {
    AudioDevice::Named(path.to_str().expect("UTF-8 path").to_owned())
}

async fn switch(engine: &SipEngine, role: AudioRole, device: AudioDevice) {
    engine
        .set_audio_device(role, &device)
        .expect("queued")
        .await
        .expect("applied");
}

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn the_echo_follows_new_devices_and_survives_an_unplugged_source() {
    let _guard = exclusive();
    let lab = Lab::new();
    let second_sink = lab.work.join("second-sink.wav");
    let third_sink = lab.work.join("third-sink.wav");
    let unplugged = lab.work.join("unplugged.wav");
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let call = engine
            .call(account, &lab.target("9196", Transport::Tls))
            .expect("queued")
            .await
            .expect("calling");
        let seen = until(
            &mut events,
            call_state(call, |state| established(state) || terminated(state)),
        )
        .await;
        assert!(
            matches!(seen.last(), Some(EngineEvent::CallState { state, .. }) if established(state)),
            "{seen:?}"
        );
        tokio::time::sleep(LISTEN).await;
        switch(&engine, AudioRole::Playback, named(&second_sink)).await;
        tokio::time::sleep(LISTEN).await;

        switch(&engine, AudioRole::Capture, named(&unplugged)).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::AudioDeviceFailed { .. })
        })
        .await;
        assert!(
            matches!(
                seen.last(),
                Some(EngineEvent::AudioDeviceFailed {
                    call: failed,
                    role: AudioRole::Capture,
                    using_default: true,
                    ..
                }) if *failed == call
            ),
            "{seen:?}"
        );
        switch(&engine, AudioRole::Playback, named(&third_sink)).await;
        tokio::time::sleep(LISTEN).await;

        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        assert!(
            snapshot
                .calls
                .iter()
                .any(|summary| summary.call == call && summary.phase == CallPhase::Established)
        );
        engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("the call was still up");
        engine.shutdown().await;
    });
    for sink in [lab.sink(), second_sink, third_sink] {
        let loud = loud_samples(&sink);
        assert!(loud > 1_000, "{}: {loud} loud samples", sink.display());
    }
}
