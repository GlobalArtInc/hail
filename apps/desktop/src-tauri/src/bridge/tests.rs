use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant as StdInstant};

use super::*;
use crate::test_support::{GatedSink, ScratchDir};

const STOP: Duration = Duration::from_secs(5);
const STUCK_LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct RecordingSink {
    events: StdMutex<Vec<CoreEventPayload>>,
}

impl RecordingSink {
    fn events(&self) -> Vec<CoreEventPayload> {
        self.events.lock().unwrap().clone()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: CoreEventPayload) {
        self.events.lock().unwrap().push(event);
    }
}

fn bridge(dir: &ScratchDir) -> (Bridge, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let bridge = Bridge::new(Some(dir.path().to_path_buf()), sink.clone());
    (bridge, sink)
}

fn changed(key: &str) -> CoreEventPayload {
    CoreEventPayload::SettingsChanged {
        key: key.to_owned(),
    }
}

async fn set(bridge: &Bridge, key: &str) {
    bridge
        .settings()
        .await
        .expect("core is running")
        .set(key, true)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_events_reach_the_sink_in_order() {
    let dir = ScratchDir::new("order");
    let (bridge, sink) = bridge(&dir);

    bridge.start().await.unwrap();
    for key in ["a", "b", "c"] {
        set(&bridge, key).await;
    }
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);

    assert_eq!(
        sink.events(),
        vec![
            CoreEventPayload::Started,
            changed("a"),
            changed("b"),
            changed("c")
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_start_reuses_the_running_core() {
    let dir = ScratchDir::new("idempotent");
    let (bridge, sink) = bridge(&dir);

    let (first, second) = tokio::join!(bridge.start(), bridge.start());
    let third = bridge.start().await;
    let running = StatusPayload {
        status: CoreStatus::Running,
        data_dir_ready: true,
    };
    assert_eq!(first, Ok(running));
    assert_eq!(second, Ok(running));
    assert_eq!(third, Ok(running));
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);

    assert_eq!(sink.events(), vec![CoreEventPayload::Started]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_shuts_the_core_down_and_releases_the_database() {
    let dir = ScratchDir::new("shutdown");
    let (bridge, _sink) = bridge(&dir);

    bridge.start().await.unwrap();
    set(&bridge, "flag").await;
    assert!(dir.path().join("hail.db-wal").exists());

    let began = StdInstant::now();
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
    assert!(began.elapsed() < STOP);
    assert!(!dir.path().join("hail.db-wal").exists());
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
    assert!(bridge.settings().await.is_none());
    assert_eq!(bridge.stop(STOP).await, StopOutcome::NotRunning);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_gives_up_on_a_stuck_frontend_within_the_timeout() {
    let dir = ScratchDir::new("stuck");
    let (sink, open) = GatedSink::new();
    let bridge = Bridge::new(Some(dir.path().to_path_buf()), sink);

    bridge.start().await.unwrap();
    let began = StdInstant::now();
    let outcome = tokio::time::timeout(STUCK_LIMIT, bridge.stop(Duration::from_millis(300)))
        .await
        .expect("stop must give up on its own");
    let elapsed = began.elapsed();
    open.send(()).unwrap();

    assert_eq!(outcome, StopOutcome::TimedOut);
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_frontend_gets_a_skipped_count_instead_of_blocking_the_core() {
    let dir = ScratchDir::new("lag");
    let (sink, open) = GatedSink::new();
    let bridge = Bridge::with_event_buffer(Some(dir.path().to_path_buf()), sink.clone(), 2);

    bridge.start().await.unwrap();
    for index in 0..10 {
        set(&bridge, &format!("k{index}")).await;
    }
    open.send(()).unwrap();
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);

    assert_eq!(
        sink.events.lock().unwrap().clone(),
        vec![
            CoreEventPayload::Started,
            CoreEventPayload::EventsSkipped { count: 8 },
            changed("k8"),
            changed("k9"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restarted_core_keeps_every_event_of_both_runs() {
    let dir = ScratchDir::new("restart");
    let (bridge, sink) = bridge(&dir);

    bridge.start().await.unwrap();
    set(&bridge, "first").await;
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
    bridge.start().await.unwrap();
    set(&bridge, "second").await;
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);

    assert_eq!(
        sink.events(),
        vec![
            CoreEventPayload::Started,
            changed("first"),
            CoreEventPayload::Started,
            changed("second"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_bridge_refuses_to_start_again() {
    let dir = ScratchDir::new("closed");
    let (bridge, _sink) = bridge(&dir);

    bridge.start().await.unwrap();
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
    assert_eq!(bridge.start().await, Err(ErrorCode::Stopping));
    assert_eq!(bridge.stop(STOP).await, StopOutcome::NotRunning);
    assert_eq!(bridge.start().await, Err(ErrorCode::Stopping));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_start_reports_a_code_and_can_be_retried() {
    let dir = ScratchDir::new("retry");
    let (bridge, _sink) = bridge(&dir);
    std::fs::write(dir.path(), b"not a directory").unwrap();

    assert_eq!(bridge.start().await, Err(ErrorCode::Failed));
    assert_eq!(
        bridge.status(),
        StatusPayload {
            status: CoreStatus::Failed,
            data_dir_ready: false
        }
    );

    std::fs::remove_file(dir.path()).unwrap();
    assert_eq!(
        bridge.start().await.map(|s| s.status),
        Ok(CoreStatus::Running)
    );
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}

#[tokio::test]
async fn a_missing_data_directory_fails_without_starting() {
    let sink = Arc::new(RecordingSink::default());
    let bridge = Bridge::new(None, sink.clone());

    assert_eq!(bridge.start().await, Err(ErrorCode::Failed));
    assert_eq!(bridge.status().status, CoreStatus::Failed);
    assert!(sink.events().is_empty());
}

fn wire<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

#[test]
fn payloads_match_the_frontend_contract() {
    assert_eq!(
        wire(&StatusPayload {
            status: CoreStatus::Running,
            data_dir_ready: true
        }),
        r#"{"status":"running","dataDirReady":true}"#
    );
    assert_eq!(wire(&CoreEventPayload::Started), r#"{"kind":"started"}"#);
    assert_eq!(
        wire(&changed("audio.input")),
        r#"{"kind":"settings_changed","key":"audio.input"}"#
    );
    assert_eq!(
        wire(&CoreEventPayload::EventsSkipped { count: 3 }),
        r#"{"kind":"events_skipped","count":3}"#
    );
    assert_eq!(wire(&CoreEventPayload::Unknown), r#"{"kind":"unknown"}"#);
}
