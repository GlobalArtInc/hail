use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use futures_util::future::join_all;
use tokio::sync::watch;

use crate::accounts::ENGINE_APPLY_TIMEOUT;
use crate::accounts::access::ManualAccess;
use crate::accounts::actor::{Actor, Applied, engine_key};
use crate::accounts::repo::Stored;
use crate::auth::{SecretKey, secrets};
use crate::provisioning::{Line, LineState, SipCredentials, bounded_remove};

enum Outcome<T> {
    Done(T),
    Preempted,
    TimedOut,
}

async fn access_moved(follow: Option<watch::Receiver<ManualAccess>>) {
    match follow {
        Some(mut access) => {
            if access.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        None => std::future::pending::<()>().await,
    }
}

impl Actor {
    fn desired(&self) -> BTreeMap<String, (Stored, Line)> {
        self.accounts
            .iter()
            .filter(|stored| self.access.permits(&stored.fields.domain))
            .map(|stored| {
                let key = engine_key(&stored.id);
                let line = stored.fields.line(&key);
                (key, (stored.clone(), line))
            })
            .collect()
    }

    fn current(&self, key: &str, line: &Line) -> bool {
        self.applied
            .get(key)
            .is_some_and(|applied| applied.healthy && applied.current && applied.line == *line)
    }

    pub(super) async fn reconcile(&mut self) {
        self.problems.clear();
        let mut leftover;
        loop {
            self.sync_access();
            let desired = self.desired();
            let gone: Vec<String> = self
                .applied
                .keys()
                .filter(|key| !desired.contains_key(*key))
                .cloned()
                .collect();
            self.remove_lines(gone).await;
            self.states.retain(|key, _| desired.contains_key(key));
            leftover = self.applied.keys().any(|key| !desired.contains_key(key));
            let mut interrupted = false;
            for (key, (stored, line)) in &desired {
                if self.current(key, line) {
                    continue;
                }
                if !self.apply_line(key, stored, line.clone()).await {
                    interrupted = true;
                    break;
                }
            }
            if !interrupted {
                break;
            }
        }
        self.schedule_retry(leftover);
        self.publish();
    }

    async fn remove_lines(&mut self, keys: Vec<String>) {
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
                    self.problems
                        .push(format!("account {key} could not be removed: {error}"));
                }
            }
        }
    }

    async fn apply_line(&mut self, key: &str, stored: &Stored, line: Line) -> bool {
        let loaded = self
            .preempt(secrets::load(
                &self.secrets,
                SecretKey::manual_password(&stored.id),
            ))
            .await;
        let password = match loaded {
            Outcome::Preempted => return false,
            Outcome::Done(Ok(Some(password))) => password,
            Outcome::Done(Ok(None)) => {
                self.states.insert(key.to_owned(), LineState::NoCredentials);
                return true;
            }
            Outcome::Done(Err(error)) => {
                self.states.insert(
                    key.to_owned(),
                    LineState::Failed(format!("the password cannot be read: {error}")),
                );
                return true;
            }
            Outcome::TimedOut => {
                self.states.insert(
                    key.to_owned(),
                    LineState::Failed("the password could not be read in time".to_owned()),
                );
                return true;
            }
        };
        let credentials = SipCredentials {
            auth_user: stored.fields.auth_user_or_username(),
            password,
            realm: None,
        };
        self.applied.insert(
            key.to_owned(),
            Applied {
                line: line.clone(),
                healthy: false,
                current: true,
            },
        );
        let engine = Arc::clone(&self.engine);
        let outcome = self.preempt(engine.apply(key, &line, credentials)).await;
        let state = match outcome {
            Outcome::Preempted => return false,
            Outcome::TimedOut => {
                LineState::Failed("the engine did not register the account in time".to_owned())
            }
            Outcome::Done(Ok(())) => {
                if let Some(applied) = self.applied.get_mut(key) {
                    applied.healthy = true;
                }
                LineState::Active
            }
            Outcome::Done(Err(error)) => LineState::Failed(error.to_string()),
        };
        self.states.insert(key.to_owned(), state);
        true
    }

    async fn preempt<T>(&self, work: impl Future<Output = T>) -> Outcome<T> {
        let follow = self.follow.as_ref().map(|follow| follow.access.clone());
        let deadline = self.timer.now() + ENGINE_APPLY_TIMEOUT;
        tokio::select! {
            biased;
            () = access_moved(follow) => Outcome::Preempted,
            value = work => Outcome::Done(value),
            () = self.timer.sleep_until(deadline) => Outcome::TimedOut,
        }
    }

    fn schedule_retry(&mut self, leftover: bool) {
        let troubled = leftover
            || self
                .states
                .values()
                .any(|state| matches!(state, LineState::Failed(_)))
            || self.applied.values().any(|applied| !applied.healthy);
        if troubled {
            self.retry_at = Some(self.timer.now() + self.backoff.next_delay());
        } else {
            self.retry_at = None;
            self.backoff.reset();
        }
    }
}
