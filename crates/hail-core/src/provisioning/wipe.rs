use std::collections::BTreeSet;
use std::sync::Arc;

use futures_util::future::join_all;
use tokio::sync::oneshot;

use crate::auth::{AuthError, secrets};
use crate::provisioning::actor::Actor;
use crate::provisioning::backoff::Backoff;
use crate::provisioning::engine::{AccountEngine, ENGINE_REMOVE_TIMEOUT, EngineFailure};
use crate::provisioning::plan;
use crate::provisioning::state::{Cause, ProvisioningStatus};
use crate::provisioning::timer::Timer;

pub(crate) async fn bounded_remove(
    engine: &dyn AccountEngine,
    timer: &dyn Timer,
    key: &str,
) -> Result<(), EngineFailure> {
    let deadline = timer.now() + ENGINE_REMOVE_TIMEOUT;
    tokio::select! {
        biased;
        outcome = engine.remove(key) => outcome,
        () = timer.sleep_until(deadline) => Err(EngineFailure(
            "the engine did not remove the account in time".to_owned(),
        )),
    }
}

fn concluded(cause: Cause, complete: bool) -> ProvisioningStatus {
    match cause {
        Cause::SignedOut => ProvisioningStatus::SignedOut { complete },
        Cause::SessionEnded | Cause::SessionRevoked | Cause::DeviceRevoked => {
            ProvisioningStatus::Revoked { complete }
        }
    }
}

impl Actor {
    pub(super) async fn remove_lines(&mut self, keys: Vec<String>) {
        let engine = Arc::clone(&self.engine);
        let timer = Arc::clone(&self.timer);
        let outcomes = join_all(
            keys.iter()
                .map(|key| bounded_remove(engine.as_ref(), timer.as_ref(), key)),
        )
        .await;
        for (key, outcome) in keys.iter().zip(outcomes) {
            match outcome {
                Ok(()) => {
                    self.applied.remove(key);
                }
                Err(error) => {
                    if let Some(applied) = self.applied.get_mut(key) {
                        applied.healthy = false;
                    }
                    self.problem(format!("account {key} could not be removed: {error}"));
                }
            }
        }
    }

    pub(super) async fn end(mut self, cause: Cause) -> Result<(), AuthError> {
        self.listener = None;
        let (reply, outcome) = oneshot::channel();
        tokio::spawn(self.finish(cause, reply));
        outcome.await.unwrap_or(Err(AuthError::TaskFailed))
    }

    async fn finish(mut self, cause: Cause, reply: oneshot::Sender<Result<(), AuthError>>) {
        let mut complete = self.wipe().await;
        self.publish();
        let signed_out = self.session.sign_out().await;
        if let Err(error) = &signed_out {
            self.problem(format!("the session could not be signed out: {error}"));
        }
        self.status = concluded(cause, complete);
        self.publish();
        let _ = reply.send(match cause {
            Cause::SignedOut => signed_out,
            Cause::SessionEnded | Cause::SessionRevoked | Cause::DeviceRevoked => Ok(()),
        });
        let mut backoff = Backoff::new(self.intervals.retry_min, self.intervals.retry_max);
        while !complete {
            let deadline = self.timer.now() + backoff.next_delay();
            self.timer.sleep_until(deadline).await;
            if !self.claim.current() {
                self.problem("a newer session took over before the wipe completed".to_owned());
                self.publish();
                return;
            }
            complete = self.wipe().await;
            self.status = concluded(cause, complete);
            self.publish();
        }
    }

    async fn wipe(&mut self) -> bool {
        let mut complete = true;
        let mut ids: BTreeSet<String> = self.applied.keys().cloned().collect();
        match self.cache.credential_ids().await {
            Ok(found) => ids.extend(found),
            Err(error) => {
                complete = false;
                self.problem(format!("the stored credentials cannot be listed: {error}"));
            }
        }
        if let Some(loaded) = &self.loaded {
            ids.extend(
                loaded
                    .profile
                    .accounts
                    .iter()
                    .filter_map(|entry| entry.parsed())
                    .map(|account| account.id.clone())
                    .filter(|id| plan::usable_id(id)),
            );
        }
        let mut kept = Vec::new();
        for id in ids {
            if let Err(error) = secrets::delete(&self.secrets, self.password_key(&id)).await {
                self.problem(format!(
                    "the password of account {id} cannot be deleted: {error}"
                ));
                kept.push(id);
            }
        }
        let keys: Vec<String> = self.applied.keys().cloned().collect();
        self.remove_lines(keys).await;
        complete &= kept.is_empty() && self.applied.is_empty();
        match self.cache.wipe(kept).await {
            Ok(()) => self.shared.history_purged(),
            Err(error) => {
                complete = false;
                self.problem(format!("the profile cache cannot be cleared: {error}"));
            }
        }
        self.loaded = None;
        self.entries.clear();
        self.states.clear();
        complete
    }
}
