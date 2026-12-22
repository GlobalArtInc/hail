use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hail_client::{Client, Health, Request};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::error::{ErrorCode, report};
use crate::feed::{Feed, FeedHandle, Outlet};
use crate::incoming::{self, Derive, Panel};
use crate::launch::Launcher;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    NotRunning,
    Clean,
    Failed,
    TimedOut,
}

struct Running {
    client: Arc<Client>,
    feed: Feed,
}

enum Slot {
    Idle,
    Running(Running),
    Closed,
}

pub struct Bridge {
    data_dir: Option<PathBuf>,
    launcher: Launcher,
    derive: Derive,
    panel: Arc<dyn Panel>,
    lifecycle: tokio::sync::Mutex<()>,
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
    pub fn new(data_dir: Option<PathBuf>, launcher: Launcher, panel: Arc<dyn Panel>) -> Bridge {
        Bridge::with_derive(data_dir, launcher, panel, incoming::ringing)
    }

    pub fn with_derive(
        data_dir: Option<PathBuf>,
        launcher: Launcher,
        panel: Arc<dyn Panel>,
        derive: Derive,
    ) -> Bridge {
        let (status, _) = watch::channel(StatusPayload {
            status: CoreStatus::Stopped,
            data_dir_ready: false,
        });
        Bridge {
            data_dir,
            launcher,
            derive,
            panel,
            lifecycle: tokio::sync::Mutex::new(()),
            slot: Mutex::new(Slot::Idle),
            status,
        }
    }

    pub fn status(&self) -> StatusPayload {
        *self.status.borrow()
    }

    pub async fn start(&self) -> Result<Value, ErrorCode> {
        self.launch().await?;
        self.core_status().await
    }

    pub async fn core_status(&self) -> Result<Value, ErrorCode> {
        match self.running() {
            Ok((client, _)) => client.execute(Request::CoreStatus).await,
            Err(_) => serde_json::to_value(self.status()).map_err(|_| ErrorCode::Failed),
        }
    }

    pub async fn execute(&self, request: Request) -> Result<Value, ErrorCode> {
        let (client, feed) = self.running()?;
        let outcome = client.execute(request).await;
        feed.flush().await?;
        outcome
    }

    pub async fn avatar(&self, user_id: &str, token: &str) -> Option<Vec<u8>> {
        let (client, _) = self.running().ok()?;
        client.avatar(user_id, token).await
    }

    pub fn ready(&self) -> Result<(), ErrorCode> {
        self.running().map(|_| ())
    }

    pub async fn subscribe_state(&self, outlet: Box<dyn Outlet>) -> Result<(), ErrorCode> {
        let (_, feed) = self.running()?;
        feed.attach_state(outlet).await
    }

    pub async fn subscribe_incoming(&self, outlet: Box<dyn Outlet>) -> Result<(), ErrorCode> {
        let (_, feed) = self.running()?;
        feed.attach_incoming(outlet).await
    }

    pub async fn ringing(&self, call_id: &str) -> Result<bool, ErrorCode> {
        let (_, feed) = self.running()?;
        feed.flush().await?;
        Ok(feed.is_ringing(call_id))
    }

    pub async fn close(&self, timeout: Duration) -> StopOutcome {
        self.halt(timeout, true).await
    }

    #[cfg(test)]
    pub(crate) async fn stop(&self, timeout: Duration) -> StopOutcome {
        self.halt(timeout, false).await
    }

    #[cfg(test)]
    pub(crate) fn client(&self) -> Result<Arc<Client>, ErrorCode> {
        self.running().map(|(client, _)| client)
    }

    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn running(&self) -> Result<(Arc<Client>, FeedHandle), ErrorCode> {
        match &*self.slot() {
            Slot::Running(running) => Ok((Arc::clone(&running.client), running.feed.handle())),
            Slot::Idle => Err(ErrorCode::Unavailable),
            Slot::Closed => Err(ErrorCode::Stopping),
        }
    }

    async fn launch(&self) -> Result<(), ErrorCode> {
        let _lifecycle = self.lifecycle.lock().await;
        match &*self.slot() {
            Slot::Running(_) => return Ok(()),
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
        let launched = self.launcher.launch(data_dir.clone()).await;
        let ready = match tokio::task::spawn_blocking(move || data_dir.is_dir()).await {
            Ok(ready) => ready,
            Err(error) => {
                report("core start", &error);
                false
            }
        };
        guard.armed = false;
        let client = match launched {
            Ok(client) => Arc::new(client),
            Err(error) => {
                report("core start failed", &error);
                self.publish(CoreStatus::Failed, ready);
                return Err(ErrorCode::Failed);
            }
        };
        let subscription = match client.subscribe().await {
            Ok(subscription) => subscription,
            Err(code) => {
                report("core state subscription failed", &code.as_str());
                client.shutdown().await;
                self.publish(CoreStatus::Failed, ready);
                return Err(ErrorCode::Failed);
            }
        };
        let feed = Feed::start(
            Arc::clone(&client),
            subscription,
            self.derive,
            Arc::clone(&self.panel),
        );
        *self.slot() = Slot::Running(Running { client, feed });
        self.publish(CoreStatus::Running, ready);
        Ok(())
    }

    async fn halt(&self, timeout: Duration, close: bool) -> StopOutcome {
        let deadline = Instant::now() + timeout;
        let Ok(_lifecycle) = timeout_at(deadline, self.lifecycle.lock()).await else {
            report("core stop", &"timed out waiting for a pending start");
            return StopOutcome::TimedOut;
        };
        let taken = {
            let mut slot = self.slot();
            let next = if close || matches!(*slot, Slot::Closed) {
                Slot::Closed
            } else {
                Slot::Idle
            };
            std::mem::replace(&mut *slot, next)
        };
        let Slot::Running(Running { client, feed }) = taken else {
            return StopOutcome::NotRunning;
        };
        feed.abort();
        let crashed = *client.health().borrow() == Health::Crashed;
        let mut outcome = match timeout_at(deadline, client.shutdown()).await {
            Ok(()) if crashed => StopOutcome::Failed,
            Ok(()) => StopOutcome::Clean,
            Err(_) => {
                report("core shutdown", &"timed out");
                StopOutcome::TimedOut
            }
        };
        if !feed.join(deadline).await {
            report("core state stream", &"timed out stopping");
            outcome = StopOutcome::TimedOut;
        }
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

#[cfg(test)]
mod tests;
