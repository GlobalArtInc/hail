mod audio_support;
mod common;

use audio_support::{FakeBackend, FakeSink, id, named, no_routes, office, routes};
use common::TempDir;
use hail_core::audio::{AudioRole, DeviceChoice, RouteTarget};
use hail_core::{Core, CoreConfig};

#[tokio::test(flavor = "multi_thread")]
async fn a_new_handle_routes_only_after_the_old_one_stopped_routing() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let (sink, mut routed) = FakeSink::new();
    let first = core
        .start_audio(FakeBackend::new(office()), sink.clone())
        .expect("audio starts");
    assert_eq!(routes(&mut routed, 3).await.len(), 3);

    sink.hold_next_route();
    first
        .select(AudioRole::Capture, DeviceChoice::Device(id("headset")))
        .unwrap();
    assert!(sink.wait_holding(), "the first handle is routing");
    drop(first);
    let second = core
        .start_audio(FakeBackend::new(office()), sink.clone())
        .expect("the first handle is gone");
    no_routes(&mut routed).await;

    sink.release();
    assert_eq!(
        routes(&mut routed, 4).await,
        vec![
            (AudioRole::Capture, named("Evolve 65")),
            (AudioRole::Capture, RouteTarget::SystemDefault),
            (AudioRole::Playback, RouteTarget::SystemDefault),
            (AudioRole::Ring, RouteTarget::SystemDefault),
        ]
    );
    no_routes(&mut routed).await;
    drop(second);
    core.shutdown().await.unwrap();
}
