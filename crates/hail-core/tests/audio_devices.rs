mod audio_support;
mod common;

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use audio_support::{
    FakeBackend, FakeSink, WAIT, device, events_until, id, named, no_routes, office, routes,
};
use common::TempDir;
use hail_core::audio::{
    AudioDevices, AudioError, AudioRole, DeviceChoice, DeviceList, RouteError, RouteTarget,
};
use hail_core::{Core, CoreConfig, CoreError, CoreEvent, EventSubscription};
use tokio::sync::mpsc::UnboundedReceiver;

type Received = UnboundedReceiver<(AudioRole, RouteTarget)>;

struct Bench {
    _dir: TempDir,
    core: Core,
    events: EventSubscription,
    backend: Arc<FakeBackend>,
    sink: Arc<FakeSink>,
    routed: Received,
    devices: AudioDevices,
}

async fn bench(list: DeviceList, first_replies: &[Result<(), RouteError>]) -> Bench {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let events = core.subscribe().unwrap();
    let backend = FakeBackend::new(list);
    let (sink, routed) = FakeSink::new();
    for reply in first_replies {
        sink.reply_next(*reply);
    }
    let devices = core
        .start_audio(backend.clone(), sink.clone())
        .expect("audio starts");
    Bench {
        _dir: dir,
        core,
        events,
        backend,
        sink,
        routed,
        devices,
    }
}

async fn started(list: DeviceList) -> Bench {
    let mut bench = bench(list, &[]).await;
    let first = routes(&mut bench.routed, 3).await;
    assert_eq!(
        first,
        AudioRole::ALL.map(|role| (role, RouteTarget::SystemDefault))
    );
    bench
}

fn ids(devices: &[hail_core::audio::ListedDevice]) -> Vec<&str> {
    devices.iter().map(|device| device.id.as_str()).collect()
}

fn choose(text: &str) -> DeviceChoice {
    DeviceChoice::Device(id(text))
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_on_the_system_defaults_and_splits_inputs_from_outputs() {
    let bench = started(office()).await;
    let snapshot = bench.devices.snapshot();
    assert!(snapshot.available);
    assert_eq!(ids(&snapshot.inputs), ["builtin-mic", "headset"]);
    assert_eq!(
        ids(&snapshot.outputs),
        ["builtin-speakers", "headset", "display"]
    );
    assert!(snapshot.inputs[0].is_default && !snapshot.inputs[1].is_default);
    assert_eq!(snapshot.capture.active, Some(id("builtin-mic")));
    assert_eq!(snapshot.playback.active, Some(id("builtin-speakers")));
    assert_eq!(snapshot.ring.active, Some(id("builtin-speakers")));
    assert!(!snapshot.capture.fallback);
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_is_cleaned_before_anyone_sees_it() {
    let mut list = office();
    list.devices
        .push(device("headset", "Duplicate", true, true));
    list.devices.push(device("", "No id", true, false));
    list.devices.push(device("nameless", "", true, false));
    list.devices
        .push(device("silent", "No streams", false, false));
    list.default_input = Some(id("display"));
    let bench = started(list).await;
    let snapshot = bench.devices.snapshot();
    assert_eq!(ids(&snapshot.inputs), ["builtin-mic", "headset"]);
    assert_eq!(snapshot.inputs[1].name, "Evolve 65");
    assert_eq!(snapshot.capture.active, None);
    assert!(snapshot.inputs.iter().all(|device| !device.is_default));
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn unplugging_the_chosen_headset_moves_its_roles_to_the_default_and_back() {
    let mut bench = started(office()).await;
    bench
        .devices
        .select(AudioRole::Capture, choose("headset"))
        .unwrap();
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Capture, named("Evolve 65"))]
    );
    bench
        .devices
        .select(AudioRole::Playback, choose("headset"))
        .unwrap();
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Playback, named("Evolve 65"))]
    );
    let playback_moved = |event: &CoreEvent| {
        *event
            == CoreEvent::AudioRouteChanged {
                role: AudioRole::Playback,
            }
    };
    events_until(&mut bench.events, playback_moved).await;

    bench.backend.unplug("headset");
    let mut moved = routes(&mut bench.routed, 2).await;
    moved.sort_by_key(|(role, _)| *role);
    assert_eq!(
        moved,
        [
            (AudioRole::Capture, RouteTarget::SystemDefault),
            (AudioRole::Playback, RouteTarget::SystemDefault),
        ]
    );
    no_routes(&mut bench.routed).await;
    let seen = events_until(&mut bench.events, playback_moved).await;
    assert!(seen.contains(&CoreEvent::AudioDevicesChanged), "{seen:?}");
    assert!(seen.contains(&CoreEvent::AudioRouteChanged {
        role: AudioRole::Capture
    }));
    let snapshot = bench.devices.snapshot();
    assert_eq!(ids(&snapshot.inputs), ["builtin-mic"]);
    assert_eq!(ids(&snapshot.outputs), ["builtin-speakers", "display"]);
    assert_eq!(snapshot.capture.choice, choose("headset"));
    assert_eq!(snapshot.capture.active, Some(id("builtin-mic")));
    assert!(snapshot.capture.fallback);
    assert!(!snapshot.ring.fallback);

    bench.backend.change(|list| {
        list.devices
            .push(device("headset", "Evolve 65", true, true))
    });
    let mut back = routes(&mut bench.routed, 2).await;
    back.sort_by_key(|(role, _)| *role);
    assert_eq!(
        back,
        [
            (AudioRole::Capture, named("Evolve 65")),
            (AudioRole::Playback, named("Evolve 65")),
        ]
    );
    assert!(!bench.devices.snapshot().capture.fallback);
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn each_role_follows_its_own_choice_and_ring_draws_from_outputs() {
    let mut bench = started(office()).await;
    for (role, text) in [
        (AudioRole::Ring, "builtin-mic"),
        (AudioRole::Playback, "builtin-mic"),
        (AudioRole::Capture, "display"),
        (AudioRole::Capture, "unknown"),
    ] {
        assert!(
            matches!(
                bench.devices.select(role, choose(text)),
                Err(CoreError::UnknownAudioDevice)
            ),
            "{role:?} {text}"
        );
    }
    bench
        .devices
        .select(AudioRole::Ring, choose("display"))
        .unwrap();
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Ring, named("LG Display"))]
    );
    no_routes(&mut bench.routed).await;

    bench
        .backend
        .change(|list| list.default_input = Some(id("headset")));
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Capture, RouteTarget::SystemDefault)]
    );
    no_routes(&mut bench.routed).await;
    bench
        .backend
        .change(|list| list.default_output = Some(id("headset")));
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Playback, RouteTarget::SystemDefault)]
    );
    no_routes(&mut bench.routed).await;
    let snapshot = bench.devices.snapshot();
    assert_eq!(snapshot.capture.active, Some(id("headset")));
    assert_eq!(snapshot.playback.active, Some(id("headset")));
    assert_eq!(snapshot.ring.active, Some(id("display")));
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_listing_keeps_the_last_devices_and_is_reported() {
    let mut bench = started(office()).await;
    bench.backend.fail(true);
    events_until(&mut bench.events, |event| {
        *event == CoreEvent::AudioDevicesUnavailable
    })
    .await;
    let snapshot = bench.devices.snapshot();
    assert!(!snapshot.available);
    assert_eq!(
        snapshot.error,
        Some(AudioError::Platform {
            operation: "listing audio devices",
            status: -1,
        })
    );
    assert_eq!(ids(&snapshot.inputs), ["builtin-mic", "headset"]);
    no_routes(&mut bench.routed).await;

    bench.backend.fail(false);
    events_until(&mut bench.events, |event| {
        *event == CoreEvent::AudioDevicesChanged
    })
    .await;
    let snapshot = bench.devices.snapshot();
    assert!(snapshot.available && snapshot.error.is_none());
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_engine_gets_the_route_again() {
    let mut bench = bench(office(), &[Err(RouteError::Busy)]).await;
    assert_eq!(
        routes(&mut bench.routed, 4).await,
        [
            (AudioRole::Capture, RouteTarget::SystemDefault),
            (AudioRole::Playback, RouteTarget::SystemDefault),
            (AudioRole::Ring, RouteTarget::SystemDefault),
            (AudioRole::Capture, RouteTarget::SystemDefault),
        ]
    );
    no_routes(&mut bench.routed).await;
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_device_falls_back_to_the_default_once() {
    let mut bench = started(office()).await;
    bench.sink.reply_next(Err(RouteError::Rejected));
    bench
        .devices
        .select(AudioRole::Capture, choose("headset"))
        .unwrap();
    assert_eq!(
        routes(&mut bench.routed, 2).await,
        [
            (AudioRole::Capture, named("Evolve 65")),
            (AudioRole::Capture, RouteTarget::SystemDefault),
        ]
    );
    events_until(&mut bench.events, |event| {
        *event
            == CoreEvent::AudioRouteFailed {
                role: AudioRole::Capture,
            }
    })
    .await;
    let snapshot = bench.devices.snapshot();
    assert_eq!(snapshot.capture.active, Some(id("builtin-mic")));
    assert!(snapshot.capture.fallback);
    bench.backend.hot_plug();
    no_routes(&mut bench.routed).await;

    bench.sink.reply_next(Err(RouteError::Stopped));
    bench
        .devices
        .select(AudioRole::Playback, choose("headset"))
        .unwrap();
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Playback, named("Evolve 65"))]
    );
    events_until(&mut bench.events, |event| {
        *event
            == CoreEvent::AudioRouteFailed {
                role: AudioRole::Playback,
            }
    })
    .await;
    no_routes(&mut bench.routed).await;
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn hot_plug_notifications_never_list_devices_on_the_notifying_thread() {
    let mut bench = started(office()).await;
    bench.backend.close_gate();
    let backend = bench.backend.clone();
    let (done, notified) = mpsc::channel();
    std::thread::Builder::new()
        .name("audio-hal".to_owned())
        .spawn(move || {
            let begun = Instant::now();
            backend.hot_plug();
            done.send(begun.elapsed()).expect("the test waits");
        })
        .expect("notifier thread");
    let elapsed = notified.recv_timeout(WAIT).expect("the notifier returned");
    assert!(elapsed < Duration::from_millis(200), "{elapsed:?}");
    assert!(bench.backend.wait_inside(2), "the worker lists devices");

    let devices = bench.devices.clone();
    let (answered, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let snapshot = devices.snapshot();
        let selected = devices.select(AudioRole::Capture, choose("headset"));
        answered
            .send((snapshot.available, selected.is_ok()))
            .expect("the test waits");
    });
    assert_eq!(answer.recv_timeout(WAIT), Ok((true, true)));
    bench.backend.open_gate();
    assert_eq!(
        routes(&mut bench.routed, 1).await,
        [(AudioRole::Capture, named("Evolve 65"))]
    );
    let threads = bench.backend.listing_threads();
    assert!(
        threads.iter().all(|thread| thread != "audio-hal"),
        "{threads:?}"
    );
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_handle_stops_watching_and_routing() {
    let mut bench = started(office()).await;
    assert!(bench.backend.watching());
    let backend = bench.backend.clone();
    drop(bench.devices);
    assert!(!backend.watching());
    backend.unplug("builtin-mic");
    no_routes(&mut bench.routed).await;
    drop(bench.sink);
    bench.core.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_one_handle_routes_audio_at_a_time() {
    let bench = started(office()).await;
    let (second_sink, mut second_routed) = FakeSink::new();
    let refused = bench
        .core
        .start_audio(FakeBackend::new(office()), second_sink.clone());
    assert!(matches!(refused, Err(CoreError::AudioAlreadyStarted)));
    no_routes(&mut second_routed).await;

    drop(bench.devices);
    let replacement = bench
        .core
        .start_audio(FakeBackend::new(office()), second_sink)
        .expect("the first handle is gone");
    assert_eq!(routes(&mut second_routed, 3).await.len(), 3);
    drop(replacement);
    bench.core.shutdown().await.unwrap();
}
