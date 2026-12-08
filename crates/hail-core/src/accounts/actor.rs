use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{mpsc, oneshot, watch};

use crate::accounts::MAX_MANUAL_ACCOUNTS;
use crate::accounts::access::ManualAccess;
use crate::accounts::error::{Field, ManualError};
use crate::accounts::input::ManualAccountInput;
use crate::accounts::model::{
    AccountEntry, AccountOrigin, AccountStatus, ManualDetails, ManualState, View,
};
use crate::accounts::repo::{Repo, Stored};
use crate::auth::{SecretKey, SecretStore, secrets};
use crate::provisioning::{AccountEngine, Backoff, Line, LineState, Shared, Timer};

pub(crate) enum Command {
    Create {
        input: ManualAccountInput,
        reply: oneshot::Sender<Result<String, ManualError>>,
    },
    Update {
        id: String,
        input: ManualAccountInput,
        reply: oneshot::Sender<Result<(), ManualError>>,
    },
    Delete {
        id: String,
        reply: oneshot::Sender<Result<(), ManualError>>,
    },
    Standalone {
        reply: oneshot::Sender<()>,
    },
    Follow {
        shared: Arc<Shared>,
        reply: oneshot::Sender<()>,
    },
    Sync {
        reply: oneshot::Sender<()>,
    },
}

pub(super) struct Follow {
    pub(super) access: watch::Receiver<ManualAccess>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Applied {
    pub(super) line: Line,
    pub(super) healthy: bool,
    pub(super) current: bool,
}

pub(crate) struct Actor {
    pub(super) repo: Repo,
    pub(super) secrets: Arc<dyn SecretStore>,
    pub(super) engine: Arc<dyn AccountEngine>,
    pub(super) timer: Arc<dyn Timer>,
    pub(super) view: Arc<View>,
    pub(super) accounts: Vec<Stored>,
    pub(super) access: ManualAccess,
    pub(super) follow: Option<Follow>,
    pub(super) applied: BTreeMap<String, Applied>,
    pub(super) states: BTreeMap<String, LineState>,
    pub(super) problems: Vec<String>,
    pub(super) notices: Vec<String>,
    pub(super) backoff: Backoff,
    pub(super) retry_at: Option<Instant>,
}

pub(super) fn engine_key(id: &str) -> String {
    format!("manual:{id}")
}

fn new_id() -> Result<String, ManualError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| ManualError::NoRandomness)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

async fn access_changed(follow: &mut Option<watch::Receiver<ManualAccess>>) {
    match follow {
        Some(access) => {
            if access.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        None => std::future::pending::<()>().await,
    }
}

impl Actor {
    pub(crate) async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        loop {
            let mut changes = self.follow.as_ref().map(|follow| follow.access.clone());
            let retry = match self.retry_at {
                Some(deadline) => self.timer.sleep_until(deadline),
                None => Box::pin(std::future::pending()),
            };
            tokio::select! {
                biased;
                () = access_changed(&mut changes) => self.reconcile().await,
                command = commands.recv() => match command {
                    Some(command) => self.handle(command).await,
                    None => return,
                },
                () = retry => self.reconcile().await,
            }
        }
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Create { input, reply } => {
                let outcome = self.create(input).await;
                self.reconcile().await;
                let _ = reply.send(outcome);
            }
            Command::Update { id, input, reply } => {
                let outcome = self.update(&id, input).await;
                self.reconcile().await;
                let _ = reply.send(outcome);
            }
            Command::Delete { id, reply } => {
                let outcome = self.delete(&id).await;
                self.reconcile().await;
                let _ = reply.send(outcome);
            }
            Command::Standalone { reply } => {
                self.follow = None;
                self.access = ManualAccess::Standalone;
                self.view.follow(None);
                self.reconcile().await;
                let _ = reply.send(());
            }
            Command::Follow { shared, reply } => {
                self.follow = Some(Follow {
                    access: shared.access.subscribe(),
                });
                self.view.follow(Some(shared));
                self.reconcile().await;
                let _ = reply.send(());
            }
            Command::Sync { reply } => {
                self.reconcile().await;
                let _ = reply.send(());
            }
        }
    }

    pub(super) fn sync_access(&mut self) {
        if let Some(follow) = &mut self.follow {
            self.access = follow.access.borrow_and_update().clone();
        }
    }

    fn index_of(&self, id: &str) -> Result<usize, ManualError> {
        self.accounts
            .iter()
            .position(|stored| stored.id == id)
            .ok_or(ManualError::NotFound)
    }

    async fn create(&mut self, input: ManualAccountInput) -> Result<String, ManualError> {
        let validated = input.validate()?;
        let password = validated
            .password
            .ok_or(ManualError::Invalid(Field::Password))?;
        self.sync_access();
        if !self.access.permits_changes(&validated.fields.domain) {
            return Err(ManualError::Forbidden);
        }
        if self.accounts.len() >= MAX_MANUAL_ACCOUNTS {
            return Err(ManualError::TooMany);
        }
        let stored = Stored {
            id: new_id()?,
            fields: validated.fields,
        };
        secrets::save(
            &self.secrets,
            SecretKey::manual_password(&stored.id),
            password,
        )
        .await?;
        if let Err(error) = self.repo.insert(&stored).await {
            self.forget_password(&stored.id).await;
            return Err(error);
        }
        let id = stored.id.clone();
        self.accounts.push(stored);
        Ok(id)
    }

    async fn update(&mut self, id: &str, input: ManualAccountInput) -> Result<(), ManualError> {
        let index = self.index_of(id)?;
        self.sync_access();
        if !self
            .access
            .permits_changes(&self.accounts[index].fields.domain)
        {
            return Err(ManualError::Forbidden);
        }
        let validated = input.validate()?;
        if !self.access.permits_changes(&validated.fields.domain) {
            return Err(ManualError::Forbidden);
        }
        let stored = Stored {
            id: id.to_owned(),
            fields: validated.fields,
        };
        self.repo.update(&stored).await?;
        if let Some(password) = validated.password {
            let saved =
                secrets::save(&self.secrets, SecretKey::manual_password(id), password).await;
            if let Err(error) = saved {
                let previous = self.accounts[index].clone();
                if let Err(revert) = self.repo.update(&previous).await {
                    self.notices.push(format!(
                        "account {id} keeps its new settings with the old password: {revert}"
                    ));
                    self.accounts[index] = stored;
                }
                return Err(error.into());
            }
            if let Some(applied) = self.applied.get_mut(&engine_key(id)) {
                applied.current = false;
            }
        }
        self.accounts[index] = stored;
        Ok(())
    }

    async fn delete(&mut self, id: &str) -> Result<(), ManualError> {
        let index = self.index_of(id)?;
        self.sync_access();
        if !self.access.permits(&self.accounts[index].fields.domain) {
            return Err(ManualError::Forbidden);
        }
        secrets::delete(&self.secrets, SecretKey::manual_password(id)).await?;
        self.repo.delete(id).await?;
        self.accounts.remove(index);
        Ok(())
    }

    async fn forget_password(&mut self, id: &str) {
        if let Err(error) = secrets::delete(&self.secrets, SecretKey::manual_password(id)).await {
            self.notices.push(format!(
                "the password of account {id} cannot be deleted: {error}"
            ));
        }
    }

    pub(crate) fn publish(&self) {
        let entries = self
            .accounts
            .iter()
            .map(|stored| {
                let fields = &stored.fields;
                if !self.access.permits(&fields.domain) {
                    return AccountEntry {
                        origin: AccountOrigin::Manual,
                        id: Some(stored.id.clone()),
                        label: None,
                        locked: false,
                        status: AccountStatus::DisabledByPolicy,
                        manual: None,
                    };
                }
                let state = self
                    .states
                    .get(&engine_key(&stored.id))
                    .cloned()
                    .unwrap_or(LineState::Pending);
                AccountEntry {
                    origin: AccountOrigin::Manual,
                    id: Some(stored.id.clone()),
                    label: Some(fields.label.clone()),
                    locked: false,
                    status: AccountStatus::Line(state),
                    manual: Some(ManualDetails {
                        display_name: fields.display_name.clone(),
                        username: fields.username.clone(),
                        auth_user: fields.auth_user.clone(),
                        domain: fields.domain.clone(),
                        port: fields.port,
                        transport: fields.transport,
                        srtp: fields.srtp,
                    }),
                }
            })
            .collect();
        let mut problems = self.notices.clone();
        problems.extend(self.problems.iter().cloned());
        self.view.set(ManualState {
            access: self.access.clone(),
            entries,
            problems,
        });
    }
}
