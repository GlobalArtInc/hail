mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_client::engine::{EngineAccount, EngineSignal, LineRegistration};
use hail_client::wire::{AccountStatusWire, Applied, Message, Mirror, Notice, Slice};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use hail_sip::{AudioDevice, AudioRole};
use serde_json::json;

use support::{Rig, TempDir, WAIT, manual_create, next, quiet, request, settled, until};

fn select(device: &str) -> hail_client::Request {
    request(json!({ "cmd": "audio_select", "args": { "role": "capture", "device": device } }))
}

async fn ready(rig: &Rig) -> (hail_client::Client, hail_client::Subscription, Mirror) {
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    (client, stream, mirror)
}

async fn routed(rig: &Rig, route: (AudioRole, AudioDevice)) {
    tokio::time::timeout(WAIT, async {
        while !rig.port.routes.lock().unwrap().contains(&route) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{route:?} did not reach the engine"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_is_sent_as_the_next_rev_before_its_request_resolves() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut stream, mirror) = ready(&rig).await;
    let last = mirror.last_rev().unwrap();
    client.execute(select("headset")).await.unwrap();
    let sent = tokio::time::timeout(Duration::ZERO, stream.recv())
        .await
        .expect("the request resolved before its change was sent")
        .unwrap();
    let Message::Slice { rev, slice } = sent else {
        panic!("a change was not sent as a slice");
    };
    assert_eq!(rev, last + 1);
    let Slice::Audio(audio) = *slice else {
        panic!("the change went to another slice");
    };
    assert_eq!(audio.capture.choice, "headset");
    assert_eq!(
        client.execute(select("gone-device")).await,
        Err(hail_client::ErrorCode::NotFound)
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_selected_device_is_routed_to_the_engine_by_its_name() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, _stream, _mirror) = ready(&rig).await;
    for role in [AudioRole::Capture, AudioRole::Playback, AudioRole::Ring] {
        routed(&rig, (role, AudioDevice::Default)).await;
    }
    client.execute(select("headset")).await.unwrap();
    routed(
        &rig,
        (AudioRole::Capture, AudioDevice::Named("Headset".to_owned())),
    )
    .await;
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_while_nothing_changes() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut stream, _) = ready(&rig).await;
    for _ in 0..3 {
        client
            .execute(request(json!({ "cmd": "core_status" })))
            .await
            .unwrap();
    }
    assert_eq!(quiet(&mut stream).await, None);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_engine_events_resend_the_whole_state() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut stream, mut mirror) = ready(&rig).await;
    client.execute(manual_create("pass-3333")).await.unwrap();
    until(&mut stream, &mut mirror, |state| {
        state
            .accounts
            .first()
            .is_some_and(|account| account.status == AccountStatusWire::Registered)
    })
    .await;
    rig.port.signal(EngineSignal::Registration {
        account: EngineAccount(1),
        state: LineRegistration::Registering,
    });
    until(&mut stream, &mut mirror, |state| {
        state.accounts[0].status == AccountStatusWire::Registering
    })
    .await;
    let last = mirror.last_rev().unwrap();
    rig.port.signal(EngineSignal::Skipped { count: 9 });
    let Message::Snapshot { rev, state } = next(&mut stream).await else {
        panic!("skipped engine events did not resend the state");
    };
    assert_eq!(rev, last + 1);
    assert_eq!(rig.port.snapshots.load(Ordering::SeqCst), 1);
    assert_eq!(state.accounts[0].status, AccountStatusWire::Registered);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_subscriber_replaces_the_old_one_with_a_later_snapshot() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut first, mirror) = ready(&rig).await;
    let mut second = client.subscribe().await.unwrap();
    assert_eq!(first.recv().await, None);
    let Message::Snapshot { rev, .. } = next(&mut second).await else {
        panic!("the new stream did not start with a snapshot");
    };
    assert!(rev > mirror.last_rev().unwrap());
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscriber_that_does_not_read_is_dropped_and_resubscribes() {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let (client, mut stream, mut mirror) = ready(&rig).await;
    for round in 0..300 {
        let device = if round % 2 == 0 { "headset" } else { "default" };
        client.execute(select(device)).await.unwrap();
    }
    let drained = tokio::time::timeout(WAIT, async {
        let mut count = 0;
        while let Some(message) = stream.recv().await {
            assert_eq!(mirror.apply(message), Applied::Updated);
            count += 1;
        }
        count
    })
    .await
    .expect("a full stream was not closed");
    assert!(drained < 300, "{drained}");
    let mut again = client.subscribe().await.unwrap();
    assert_eq!(mirror.apply(next(&mut again).await), Applied::Updated);
    assert_eq!(mirror.state().unwrap().audio.capture.choice, "default");
    client.shutdown().await;
}

#[test]
fn the_mirror_drops_old_messages_and_asks_to_resubscribe_on_a_gap() {
    use hail_client::wire::{CoreStatus, CoreWire, WireState};
    let state = |status| -> WireState {
        let mut state: WireState = support::sample::sample_state();
        state.core = CoreWire {
            status,
            data_dir_ready: true,
        };
        state
    };
    let slice = |rev| Message::Slice {
        rev,
        slice: Box::new(Slice::DoNotDisturb(true)),
    };
    let mut mirror = Mirror::new();
    assert_eq!(mirror.apply(slice(1)), Applied::Resubscribe);
    let snapshot = Message::Snapshot {
        rev: 4,
        state: Box::new(state(CoreStatus::Running)),
    };
    assert_eq!(mirror.apply(snapshot.clone()), Applied::Updated);
    assert_eq!(mirror.apply(snapshot), Applied::Stale);
    assert_eq!(mirror.apply(slice(5)), Applied::Updated);
    assert!(mirror.state().unwrap().do_not_disturb);
    assert_eq!(mirror.apply(slice(5)), Applied::Stale);
    assert_eq!(mirror.apply(slice(7)), Applied::Resubscribe);
    assert_eq!(mirror.last_rev(), Some(5));
    let later = Message::Snapshot {
        rev: 9,
        state: Box::new(state(CoreStatus::Failed)),
    };
    assert_eq!(mirror.apply(later), Applied::Updated);
    assert_eq!(mirror.state().unwrap().core.status, CoreStatus::Failed);
}

#[test]
fn a_notice_moves_the_revision_like_a_slice_and_leaves_the_state_alone() {
    let notice = |rev| Message::Notice {
        rev,
        notice: Notice::WakeExpired {
            account_id: "edge-1".to_owned(),
            wake_id: "w-1".to_owned(),
        },
    };
    let mut mirror = Mirror::new();
    assert_eq!(mirror.apply(notice(1)), Applied::Resubscribe);
    let state = support::sample::sample_state();
    let snapshot = Message::Snapshot {
        rev: 4,
        state: Box::new(state.clone()),
    };
    assert_eq!(mirror.apply(snapshot), Applied::Updated);
    assert_eq!(mirror.apply(notice(5)), Applied::Updated);
    assert_eq!(mirror.last_rev(), Some(5));
    assert_eq!(mirror.state(), Some(&state));
    assert_eq!(mirror.apply(notice(5)), Applied::Stale);
    assert_eq!(mirror.apply(notice(7)), Applied::Resubscribe);
}
