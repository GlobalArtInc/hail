mod access;
mod actor;
mod error;
mod input;
mod lines;
mod model;
mod repo;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::accounts::actor::{Actor, Command};
use crate::accounts::model::{ManualState, View};
use crate::accounts::repo::Repo;
use crate::auth::SecretStore;
use crate::core::Core;
use crate::provisioning::{AccountEngine, Backoff, Provisioning, Timer, TokioTimer};

pub use crate::accounts::access::ManualAccess;
pub use crate::accounts::error::{Field, ManualError};
pub use crate::accounts::input::ManualAccountInput;
pub use crate::accounts::model::{
    AccountEntry, AccountOrigin, AccountStatus, AccountsSnapshot, ManualDetails,
};

pub const MAX_MANUAL_ACCOUNTS: usize = 32;
pub const ENGINE_APPLY_TIMEOUT: Duration = Duration::from_secs(10);

const COMMAND_QUEUE: usize = 8;

#[derive(Clone)]
pub struct ManualConfig {
    pub retry_min: Duration,
    pub retry_max: Duration,
    pub timer: Arc<dyn Timer>,
}

impl ManualConfig {
    pub const DEFAULT_RETRY_MIN: Duration = Duration::from_secs(1);
    pub const DEFAULT_RETRY_MAX: Duration = Duration::from_secs(300);
}

impl Default for ManualConfig {
    fn default() -> ManualConfig {
        ManualConfig {
            retry_min: Self::DEFAULT_RETRY_MIN,
            retry_max: Self::DEFAULT_RETRY_MAX,
            timer: Arc::new(TokioTimer),
        }
    }
}

impl fmt::Debug for ManualConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManualConfig")
            .field("retry_min", &self.retry_min)
            .field("retry_max", &self.retry_max)
            .finish_non_exhaustive()
    }
}

pub struct ManualAccounts {
    commands: mpsc::Sender<Command>,
    view: Arc<View>,
    task: Option<JoinHandle<()>>,
}

impl fmt::Debug for ManualAccounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManualAccounts")
            .field("access", &self.view.snapshot().access)
            .finish_non_exhaustive()
    }
}

impl ManualAccounts {
    pub async fn start(
        core: &Core,
        engine: Arc<dyn AccountEngine>,
        secrets: Arc<dyn SecretStore>,
        config: ManualConfig,
    ) -> Result<ManualAccounts, ManualError> {
        let repo = Repo::new(core.store().clone());
        let loaded = repo.load().await?;
        let mut notices = Vec::new();
        if loaded.unreadable > 0 {
            notices.push(format!(
                "{} stored manual accounts cannot be read and are ignored",
                loaded.unreadable
            ));
        }
        let view = Arc::new(View::new(
            core.bus().clone(),
            ManualState {
                access: ManualAccess::Unresolved,
                entries: Vec::new(),
                problems: Vec::new(),
            },
        ));
        let actor = Actor {
            repo,
            secrets,
            engine,
            backoff: Backoff::new(config.retry_min, config.retry_max),
            timer: config.timer,
            view: Arc::clone(&view),
            accounts: loaded.accounts,
            access: ManualAccess::Unresolved,
            follow: None,
            applied: Default::default(),
            states: Default::default(),
            problems: Vec::new(),
            notices,
            retry_at: None,
        };
        actor.publish();
        let (commands, inbox) = mpsc::channel(COMMAND_QUEUE);
        let task = core.runtime_handle().spawn(actor.run(inbox));
        Ok(ManualAccounts {
            commands,
            view,
            task: Some(task),
        })
    }

    pub fn snapshot(&self) -> AccountsSnapshot {
        self.view.snapshot()
    }

    pub async fn create(&self, input: ManualAccountInput) -> Result<String, ManualError> {
        self.ask(|reply| Command::Create { input, reply }).await?
    }

    pub async fn update(&self, id: &str, input: ManualAccountInput) -> Result<(), ManualError> {
        let id = id.to_owned();
        self.ask(|reply| Command::Update { id, input, reply })
            .await?
    }

    pub async fn delete(&self, id: &str) -> Result<(), ManualError> {
        let id = id.to_owned();
        self.ask(|reply| Command::Delete { id, reply }).await?
    }

    pub async fn standalone(&self) -> Result<(), ManualError> {
        self.ask(|reply| Command::Standalone { reply }).await
    }

    pub async fn follow(&self, provisioning: &Provisioning) -> Result<(), ManualError> {
        let shared = Arc::clone(provisioning.shared());
        self.ask(|reply| Command::Follow { shared, reply }).await
    }

    pub async fn sync_now(&self) -> Result<AccountsSnapshot, ManualError> {
        self.ask(|reply| Command::Sync { reply }).await?;
        Ok(self.snapshot())
    }

    pub async fn shutdown(mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
    }

    async fn ask<T>(
        &self,
        command: impl FnOnce(oneshot::Sender<T>) -> Command,
    ) -> Result<T, ManualError> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(command(reply))
            .await
            .map_err(|_| ManualError::Stopped)?;
        answer.await.map_err(|_| ManualError::Stopped)
    }
}

impl Drop for ManualAccounts {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
