use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc::error::TryRecvError;

use crate::bridge::StopOutcome;
use crate::commands::SharedBridge;
use crate::error::ErrorCode;
use crate::test_client::{
    self, Closed, RecordingPanel, Seen, Stream, WAIT, manual_create, next, recorder, ring_accounts,
    select, settle, slow_recorder,
};
use crate::test_support::ScratchDir;

const STOP: Duration = Duration::from_secs(5);
const SLOW_WINDOW: Duration = Duration::from_millis(150);

async fn started(dir: &ScratchDir) -> SharedBridge {
    let bridge = test_client::bridge(dir);
    bridge.start().await.expect("the bridge did not start");
    bridge
}

async fn subscribed(bridge: &SharedBridge) -> (Stream, Seen) {
    let (outlet, mut stream) = recorder();
    bridge.subscribe_state(outlet).await.unwrap();
    let mut seen = Seen::default();
    settle(&mut stream, &mut seen).await;
    (stream, seen)
}

fn sent_now(stream: &mut Stream) -> Value {
    stream
        .try_recv()
        .expect("the command resolved before its message was sent")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_message_is_a_snapshot_sent_before_the_subscription_resolves() {
    let dir = ScratchDir::new("feed-first");
    let bridge = started(&dir).await;
    let (outlet, mut stream) = slow_recorder(SLOW_WINDOW);
    bridge.subscribe_state(outlet).await.unwrap();
    let first = sent_now(&mut stream);
    assert_eq!(first["type"], "snapshot");
    assert_eq!(
        first["state"]["secretStore"],
        json!({ "backend": "memory", "reason": null })
    );
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_resolves_only_after_its_slice_was_sent_with_the_next_rev() {
    let dir = ScratchDir::new("feed-order");
    let bridge = started(&dir).await;
    let (outlet, mut stream) = slow_recorder(SLOW_WINDOW);
    bridge.subscribe_state(outlet).await.unwrap();
    let mut seen = Seen::default();
    settle(&mut stream, &mut seen).await;

    bridge.execute(select("headset")).await.unwrap();
    let sent = sent_now(&mut stream);
    assert_eq!(sent["type"], "slice");
    assert_eq!(sent["rev"], seen.rev + 1);
    assert_eq!(sent["slice"], "audio");
    assert_eq!(sent["value"]["capture"]["choice"], "headset");

    assert_eq!(
        bridge.execute(select("gone-device")).await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_subscription_gets_a_fresh_snapshot_and_replaces_the_old_one() {
    let dir = ScratchDir::new("feed-replace");
    let bridge = started(&dir).await;
    let (mut old, old_seen) = subscribed(&bridge).await;

    let (outlet, mut fresh) = recorder();
    bridge.subscribe_state(outlet).await.unwrap();
    let snapshot = sent_now(&mut fresh);
    assert_eq!(snapshot["type"], "snapshot");
    assert!(snapshot["rev"].as_u64().unwrap() > old_seen.rev);
    let mut seen = Seen::default();
    seen.apply(&snapshot);

    bridge.execute(select("headset")).await.unwrap();
    let slice = sent_now(&mut fresh);
    seen.apply(&slice);
    assert_eq!(seen.state["audio"]["capture"]["choice"], "headset");
    assert_eq!(old.try_recv(), Err(TryRecvError::Disconnected));
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_that_stops_listening_is_dropped() {
    let dir = ScratchDir::new("feed-closed");
    let bridge = started(&dir).await;
    assert_eq!(
        bridge.subscribe_state(Box::new(Closed)).await,
        Err(ErrorCode::Failed)
    );
    assert_eq!(
        bridge.subscribe_incoming(Box::new(Closed)).await,
        Err(ErrorCode::Failed)
    );
    let (mut stream, _) = subscribed(&bridge).await;
    bridge.execute(select("headset")).await.unwrap();
    assert_eq!(sent_now(&mut stream)["slice"], "audio");
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_that_stops_listening_mid_stream_gets_nothing_more() {
    let dir = ScratchDir::new("feed-gone");
    let bridge = test_client::bridge_with(&dir, Arc::new(RecordingPanel::default()), ring_accounts);
    bridge.start().await.unwrap();
    let (state, state_sends) = test_client::flaky(1);
    bridge.subscribe_state(state).await.unwrap();
    let (incoming, incoming_sends) = test_client::flaky(1);
    bridge.subscribe_incoming(incoming).await.unwrap();

    let created = bridge.execute(manual_create()).await.unwrap();
    let id = created["id"].as_str().unwrap().to_owned();
    bridge.execute(select("headset")).await.unwrap();
    bridge
        .execute(test_client::request(
            json!({ "cmd": "manual_delete", "args": { "id": id } }),
        ))
        .await
        .unwrap();
    bridge.execute(select("mic")).await.unwrap();

    assert_eq!(state_sends.load(Ordering::SeqCst), 2);
    assert_eq!(incoming_sends.load(Ordering::SeqCst), 2);
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_client_subscription_is_renewed_with_a_snapshot() {
    let dir = ScratchDir::new("feed-renew");
    let bridge = started(&dir).await;
    let (mut stream, mut seen) = subscribed(&bridge).await;

    let stolen = bridge.client().unwrap().subscribe().await.unwrap();
    let renewed = next(&mut stream).await;
    assert_eq!(renewed["type"], "snapshot");
    seen.apply(&renewed);
    drop(stolen);

    bridge.execute(select("headset")).await.unwrap();
    let slice = sent_now(&mut stream);
    seen.apply(&slice);
    assert_eq!(seen.state["audio"]["capture"]["choice"], "headset");
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_incoming_channel_lists_ringing_calls_and_drives_the_panel() {
    let dir = ScratchDir::new("feed-incoming");
    let panel = Arc::new(RecordingPanel::default());
    let bridge = test_client::bridge_with(&dir, panel.clone(), ring_accounts);
    bridge.start().await.unwrap();
    let (outlet, mut incoming) = recorder();
    bridge.subscribe_incoming(outlet).await.unwrap();
    let first = sent_now(&mut incoming);
    assert_eq!(first["type"], "incoming");
    assert_eq!(first["calls"], json!([]));
    assert_eq!(bridge.ringing("1").await, Ok(false));

    let created = bridge.execute(manual_create()).await.unwrap();
    let listed = sent_now(&mut incoming);
    assert_eq!(listed["calls"][0]["callId"], "1");
    assert_eq!(listed["calls"][0]["accountLabel"], "Home PBX");
    assert_eq!(bridge.ringing("1").await, Ok(true));
    assert_eq!(bridge.ringing("2").await, Ok(false));

    let id = created["id"].as_str().unwrap().to_owned();
    bridge
        .execute(test_client::request(
            json!({ "cmd": "manual_delete", "args": { "id": id } }),
        ))
        .await
        .unwrap();
    assert_eq!(sent_now(&mut incoming)["calls"], json!([]));
    assert_eq!(bridge.ringing("1").await, Ok(false));
    tokio::time::timeout(WAIT, async {
        while panel.shown.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the panel was not shown and hidden");
    assert_eq!(*panel.shown.lock().unwrap(), vec![true, false]);
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_ends_both_streams_and_refuses_requests() {
    let dir = ScratchDir::new("feed-close");
    let bridge = started(&dir).await;
    let (mut stream, _) = subscribed(&bridge).await;
    let (outlet, mut incoming) = recorder();
    bridge.subscribe_incoming(outlet).await.unwrap();
    sent_now(&mut incoming);

    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
    assert_eq!(stream.recv().await, None);
    assert_eq!(incoming.recv().await, None);
    assert_eq!(
        bridge.execute(select("headset")).await,
        Err(ErrorCode::Stopping)
    );
    let (outlet, _) = recorder();
    assert_eq!(
        bridge.subscribe_state(outlet).await,
        Err(ErrorCode::Stopping)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_never_reaches_a_window() {
    let dir = ScratchDir::new("feed-secret");
    let bridge = test_client::bridge_with(&dir, Arc::new(RecordingPanel::default()), ring_accounts);
    bridge.start().await.unwrap();
    let (mut stream, _) = subscribed(&bridge).await;
    let (outlet, mut incoming) = recorder();
    bridge.subscribe_incoming(outlet).await.unwrap();

    let created = bridge.execute(manual_create()).await.unwrap();
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
    let mut seen = vec![created];
    while let Some(message) = stream.recv().await {
        seen.push(message);
    }
    while let Some(message) = incoming.recv().await {
        seen.push(message);
    }
    assert!(seen.len() >= 3, "{seen:?}");
    for message in seen {
        assert!(
            !message.to_string().contains(test_client::MANUAL_PASSWORD),
            "{message}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_waits_for_a_message_queued_while_the_window_was_busy() {
    let dir = ScratchDir::new("feed-busy");
    let bridge = started(&dir).await;
    let (outlet, mut stream, open) = test_client::valve(SLOW_WINDOW);
    bridge.subscribe_state(outlet).await.unwrap();
    let mut seen = Seen::default();
    seen.apply(&sent_now(&mut stream));
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Ok(message) = stream.try_recv() {
        seen.apply(&message);
    }

    let client = bridge.client().unwrap();
    client.execute(select("headset")).await.unwrap();
    let queued = {
        let bridge = Arc::clone(&bridge);
        tokio::spawn(async move {
            bridge.execute(select("mic")).await.unwrap();
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    open.send(()).unwrap();
    tokio::time::timeout(WAIT, queued).await.unwrap().unwrap();

    let mut choices = Vec::new();
    while let Ok(message) = stream.try_recv() {
        seen.apply(&message);
        choices.push(seen.state["audio"]["capture"]["choice"].clone());
    }
    assert_eq!(choices.last(), Some(&json!("mic")), "{choices:?}");
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}
