use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hail_core::{Core, CoreConfig, CoreEvent, EventSubscription};
use serde::Serialize;
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout_at};

use crate::error::{ErrorCode, report};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreStatus {
    Stopped,
    Starting,
    Running,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusPayload {
    pub status: CoreStatus,
    pub data_dir_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CoreEventPayload {
    Started,
    SettingsChanged { key: String },
    EventsSkipped { count: u64 },
    Unknown,
}

impl From<CoreEvent> for CoreEventPayload {
    fn from(event: CoreEvent) -> Self {
        match event {
            CoreEvent::Started => CoreEventPayload::Started,
            CoreEvent::SettingsChanged { key } => CoreEventPayload::SettingsChanged { key },
            CoreEvent::EventsSkipped { count } => CoreEventPayload::EventsSkipped { count },
            _ => CoreEventPayload::Unknown,
        }
    }
}

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: CoreEventPayload);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    NotRunning,
    Clean,
    Failed,
    TimedOut,
}

struct Running {
    core: Core,
    forwarder: JoinHandle<()>,
}

enum Slot {
    Idle,
    Running(Running),
    Closed,
}

pub struct Bridge {
    data_dir: Option<PathBuf>,
    event_buffer: usize,
    sink: Arc<dyn EventSink>,
    slot: Mutex<Slot>,
    status: watch::Sender<StatusPayload>,
}

struct StartingGuard<'a> {
    status: &'a watch::Sender<StatusPayload>,
    armed: bool,
}

impl Drop for StartingGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let data_dir_ready = self.status.borrow().data_dir_ready;
            self.status.send_replace(StatusPayload {
                status: CoreStatus::Failed,
                data_dir_ready,
            });
        }
    }
}

impl Bridge {
    pub fn new(data_dir: Option<PathBuf>, sink: Arc<dyn EventSink>) -> Bridge {
        Bridge::with_event_buffer(data_dir, sink, CoreConfig::DEFAULT_EVENT_BUFFER)
    }

    pub fn with_event_buffer(
        data_dir: Option<PathBuf>,
        sink: Arc<dyn EventSink>,
        event_buffer: usize,
    ) -> Bridge {
        let (status, _) = watch::channel(StatusPayload {
            status: CoreStatus::Stopped,
            data_dir_ready: false,
        });
        Bridge {
            data_dir,
            event_buffer,
            sink,
            slot: Mutex::new(Slot::Idle),
            status,
        }
    }

    pub fn status(&self) -> StatusPayload {
        *self.status.borrow()
    }

    pub async fn start(&self) -> Result<StatusPayload, ErrorCode> {
        let mut slot = self.slot.lock().await;
        match &*slot {
            Slot::Running(_) => return Ok(self.status()),
            Slot::Closed => return Err(ErrorCode::Stopping),
            Slot::Idle => {}
        }
        let Some(data_dir) = self.data_dir.clone() else {
            report("core start", &"the app data directory is unavailable");
            self.publish(CoreStatus::Failed, false);
            return Err(ErrorCode::Failed);
        };
        self.publish(CoreStatus::Starting, self.status().data_dir_ready);
        let mut guard = StartingGuard {
            status: &self.status,
            armed: true,
        };
        let mut config = CoreConfig::new(data_dir.clone());
        config.event_buffer = self.event_buffer;
        let launched = tokio::task::spawn_blocking(move || {
            let started = Core::start(config);
            (started, data_dir.is_dir())
        })
        .await;
        guard.armed = false;
        let (started, ready) = match launched {
            Ok(result) => result,
            Err(error) => {
                report("core start task failed", &error);
                self.publish(CoreStatus::Failed, false);
                return Err(ErrorCode::Failed);
            }
        };
        let core = match started {
            Ok(core) => core,
            Err(error) => {
                report("core start failed", &error);
                self.publish(CoreStatus::Failed, ready);
                return Err(ErrorCode::Failed);
            }
        };
        let subscription = match core.subscribe() {
            Ok(subscription) => subscription,
            Err(error) => {
                report("core event subscription failed", &error);
                discard(core);
                self.publish(CoreStatus::Failed, ready);
                return Err(ErrorCode::Failed);
            }
        };
        let forwarder = tokio::spawn(forward(subscription, Arc::clone(&self.sink)));
        *slot = Slot::Running(Running { core, forwarder });
        self.publish(CoreStatus::Running, ready);
        Ok(self.status())
    }

    #[cfg(test)]
    pub(crate) async fn stop(&self, timeout: Duration) -> StopOutcome {
        self.halt(timeout, false).await
    }

    pub async fn close(&self, timeout: Duration) -> StopOutcome {
        self.halt(timeout, true).await
    }

    #[cfg(test)]
    pub(crate) async fn settings(&self) -> Option<hail_core::PlainSettings> {
        match &*self.slot.lock().await {
            Slot::Running(running) => Some(running.core.settings()),
            Slot::Idle | Slot::Closed => None,
        }
    }

    async fn halt(&self, timeout: Duration, close: bool) -> StopOutcome {
        let deadline = Instant::now() + timeout;
        let Ok(mut slot) = timeout_at(deadline, self.slot.lock()).await else {
            report("core stop", &"timed out waiting for a pending start");
            return StopOutcome::TimedOut;
        };
        let next = if close || matches!(*slot, Slot::Closed) {
            Slot::Closed
        } else {
            Slot::Idle
        };
        let Slot::Running(Running { core, forwarder }) = std::mem::replace(&mut *slot, next) else {
            return StopOutcome::NotRunning;
        };
        let outcome = match timeout_at(deadline, tokio::spawn(core.shutdown())).await {
            Ok(Ok(Ok(()))) => StopOutcome::Clean,
            Ok(Ok(Err(error))) => {
                report("core shutdown failed", &error);
                StopOutcome::Failed
            }
            Ok(Err(error)) => {
                report("core shutdown task failed", &error);
                StopOutcome::Failed
            }
            Err(_) => {
                report("core shutdown", &"timed out");
                StopOutcome::TimedOut
            }
        };
        let abort = forwarder.abort_handle();
        let outcome = match timeout_at(deadline, forwarder).await {
            Ok(Ok(())) => outcome,
            Ok(Err(error)) => {
                report("core event forwarder failed", &error);
                if outcome == StopOutcome::Clean {
                    StopOutcome::Failed
                } else {
                    outcome
                }
            }
            Err(_) => {
                abort.abort();
                report("core event forwarder", &"timed out draining events");
                StopOutcome::TimedOut
            }
        };
        self.publish(CoreStatus::Stopped, self.status().data_dir_ready);
        outcome
    }

    fn publish(&self, status: CoreStatus, data_dir_ready: bool) {
        self.status.send_replace(StatusPayload {
            status,
            data_dir_ready,
        });
    }
}

fn discard(core: Core) {
    tokio::spawn(async move {
        if let Err(error) = core.shutdown().await {
            report("core shutdown after a failed start", &error);
        }
    });
}

async fn forward(mut subscription: EventSubscription, sink: Arc<dyn EventSink>) {
    while let Some(event) = subscription.recv().await {
        sink.emit(CoreEventPayload::from(event));
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex as StdMutex, mpsc};
    use std::time::{Duration, Instant as StdInstant};

    use super::*;

    const STOP: Duration = Duration::from_secs(5);

    static SCRATCH: AtomicUsize = AtomicUsize::new(0);

    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new(name: &str) -> ScratchDir {
            let unique = SCRATCH.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "hail-desktop-bridge-{name}-{}-{unique}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            ScratchDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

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

    struct GatedSink {
        events: StdMutex<Vec<CoreEventPayload>>,
        gate: StdMutex<Option<mpsc::Receiver<()>>>,
    }

    impl GatedSink {
        fn new() -> (Arc<GatedSink>, mpsc::Sender<()>) {
            let (open, gate) = mpsc::channel();
            let sink = Arc::new(GatedSink {
                events: StdMutex::new(Vec::new()),
                gate: StdMutex::new(Some(gate)),
            });
            (sink, open)
        }
    }

    impl EventSink for GatedSink {
        fn emit(&self, event: CoreEventPayload) {
            self.events.lock().unwrap().push(event);
            let gate = self.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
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
        let outcome = bridge.stop(Duration::from_millis(300)).await;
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
}
