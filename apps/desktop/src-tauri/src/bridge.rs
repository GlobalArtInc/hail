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
    Running(Box<Running>),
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
        *slot = Slot::Running(Box::new(Running { core, forwarder }));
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
        let Slot::Running(running) = std::mem::replace(&mut *slot, next) else {
            return StopOutcome::NotRunning;
        };
        let Running { core, forwarder } = *running;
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
mod tests;
