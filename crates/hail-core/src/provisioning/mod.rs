mod actor;
mod api;
mod backoff;
mod cache;
mod engine;
mod forget;
mod grace;
mod identity;
mod lines;
mod manual_access;
mod plan;
mod push;
mod registry;
mod rejection;
mod state;
mod stream;
mod timer;
mod wipe;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use thiserror::Error;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::auth::{AuthError, Session};
use crate::core::Core;
use crate::provisioning::actor::{Actor, Command, Intervals, Parts};
use crate::provisioning::api::Api;
use crate::provisioning::cache::Cache;
use crate::provisioning::rejection::Rejections;
use crate::provisioning::state::Cause;
pub(crate) use crate::provisioning::state::Shared;
use crate::provisioning::stream::{Listener, StreamSettings};

pub use crate::provisioning::engine::{
    AccountEngine, ENGINE_REMOVE_TIMEOUT, EngineFailure, EngineFuture, Line, LinePolicy,
    SipCredentials,
};
pub use crate::provisioning::forget::wipe_without_session;
pub use crate::provisioning::push::{DeviceFailure, DeviceUpdater};
pub use crate::provisioning::state::{
    LineState, ProvisionedAccount, ProvisioningSnapshot, ProvisioningStatus,
};
pub use crate::provisioning::timer::{Sleep, Timer, TokioTimer};

pub(crate) use crate::provisioning::backoff::Backoff;
pub(crate) use crate::provisioning::registry::Registry;
pub(crate) use crate::provisioning::wipe::bounded_remove;

const COMMAND_QUEUE: usize = 8;

#[derive(Clone)]
pub struct ProvisioningConfig {
    pub poll_interval: Duration,
    pub fallback_poll_interval: Duration,
    pub retry_min: Duration,
    pub retry_max: Duration,
    pub stream_idle_timeout: Duration,
    pub stream_stable_after: Duration,
    pub timer: Arc<dyn Timer>,
}

impl ProvisioningConfig {
    pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(5 * 60);
    pub const DEFAULT_FALLBACK_POLL_INTERVAL: Duration = Duration::from_secs(60);
    pub const DEFAULT_RETRY_MIN: Duration = Duration::from_secs(1);
    pub const DEFAULT_RETRY_MAX: Duration = Duration::from_secs(300);
    pub const DEFAULT_STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(75);
    pub const DEFAULT_STREAM_STABLE_AFTER: Duration = Duration::from_secs(30);

    fn validate(&self) -> Result<(), ProvisioningError> {
        let positive = [
            self.poll_interval,
            self.fallback_poll_interval,
            self.retry_min,
            self.stream_idle_timeout,
        ];
        if positive.iter().any(Duration::is_zero) {
            return Err(ProvisioningError::InvalidConfig(
                "intervals, timeouts and the minimum retry delay must be positive",
            ));
        }
        if self.retry_max < self.retry_min {
            return Err(ProvisioningError::InvalidConfig(
                "retry_max must not be shorter than retry_min",
            ));
        }
        Ok(())
    }
}

impl Default for ProvisioningConfig {
    fn default() -> ProvisioningConfig {
        ProvisioningConfig {
            poll_interval: Self::DEFAULT_POLL_INTERVAL,
            fallback_poll_interval: Self::DEFAULT_FALLBACK_POLL_INTERVAL,
            retry_min: Self::DEFAULT_RETRY_MIN,
            retry_max: Self::DEFAULT_RETRY_MAX,
            stream_idle_timeout: Self::DEFAULT_STREAM_IDLE_TIMEOUT,
            stream_stable_after: Self::DEFAULT_STREAM_STABLE_AFTER,
            timer: Arc::new(TokioTimer),
        }
    }
}

impl fmt::Debug for ProvisioningConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProvisioningConfig")
            .field("poll_interval", &self.poll_interval)
            .field("fallback_poll_interval", &self.fallback_poll_interval)
            .field("retry_min", &self.retry_min)
            .field("retry_max", &self.retry_max)
            .field("stream_idle_timeout", &self.stream_idle_timeout)
            .field("stream_stable_after", &self.stream_stable_after)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ProvisioningError {
    #[error("invalid provisioning configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("provisioning has stopped")]
    Stopped,
    #[error("some provisioned passwords or accounts could not be removed")]
    WipeIncomplete,
    #[error(transparent)]
    Auth(#[from] AuthError),
}

pub struct Provisioning {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    device: DeviceUpdater,
    task: Option<JoinHandle<Result<(), AuthError>>>,
}

impl fmt::Debug for Provisioning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Provisioning")
            .field("status", &self.shared.snapshot().status)
            .finish_non_exhaustive()
    }
}

impl Provisioning {
    pub fn start(
        core: &Core,
        session: Session,
        engine: Arc<dyn AccountEngine>,
        config: ProvisioningConfig,
    ) -> Result<Provisioning, ProvisioningError> {
        config.validate()?;
        let shared = Arc::new(Shared::new(core.bus().clone()));
        let rejections = Arc::new(Rejections::default());
        let listener = Listener::new(
            session.clone(),
            Arc::clone(&config.timer),
            StreamSettings {
                idle_timeout: config.stream_idle_timeout,
                stable_after: config.stream_stable_after,
                retry_min: config.retry_min,
                retry_max: config.retry_max,
            },
            Arc::clone(&shared),
            Arc::clone(&rejections),
        )?;
        let claim = core.provisioning().claim(session.issuer().as_str());
        let device = DeviceUpdater::new(Api::new(session.clone(), Arc::clone(&rejections))?);
        let actor = Actor::new(Parts {
            api: Api::new(session.clone(), rejections)?,
            cache: Cache::new(core.store().clone(), session.issuer().as_str()),
            session,
            engine,
            timer: config.timer,
            intervals: Intervals {
                poll: config.poll_interval,
                fallback_poll: config.fallback_poll_interval,
                retry_min: config.retry_min,
                retry_max: config.retry_max,
            },
            shared: Arc::clone(&shared),
            claim,
        });
        let (commands, inbox) = mpsc::channel(COMMAND_QUEUE);
        let task = core.runtime_handle().spawn(actor.run(inbox, listener));
        Ok(Provisioning {
            commands,
            shared,
            device,
            task: Some(task),
        })
    }

    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    pub fn snapshot(&self) -> ProvisioningSnapshot {
        self.shared.snapshot()
    }

    pub fn device(&self) -> DeviceUpdater {
        self.device.clone()
    }

    pub fn network_changed(&self) {
        self.shared.network_changed();
    }

    pub fn is_ending(&self) -> bool {
        self.shared.revocation().is_some()
    }

    pub async fn sync_now(&self) -> Result<ProvisioningSnapshot, ProvisioningError> {
        let (reply, done) = oneshot::channel();
        self.commands
            .send(Command::Sync(reply))
            .await
            .map_err(|_| ProvisioningError::Stopped)?;
        done.await.map_err(|_| ProvisioningError::Stopped)?;
        Ok(self.snapshot())
    }

    pub async fn sign_out(mut self) -> Result<(), ProvisioningError> {
        self.shared.revoke(Cause::SignedOut);
        let task = self.task.take().ok_or(ProvisioningError::Stopped)?;
        task.await.map_err(|_| ProvisioningError::Stopped)??;
        match self.snapshot().status {
            ProvisioningStatus::SignedOut { complete: false }
            | ProvisioningStatus::Revoked { complete: false } => {
                Err(ProvisioningError::WipeIncomplete)
            }
            _ => Ok(()),
        }
    }

    pub async fn shutdown(mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for Provisioning {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
