use std::collections::BTreeSet;

use hail_proto::credentials::CredentialsResponse;

use crate::auth::SecretKey;
use crate::auth::secrets;
use crate::provisioning::actor::{Actor, Source};
use crate::provisioning::api::ApiFailure;
use crate::provisioning::cache::StoredCredential;
use crate::provisioning::engine::{Line, SipCredentials};
use crate::provisioning::plan::{self, Applied, Change};
use crate::provisioning::state::{Cause, LineState};

enum Obtained {
    Ready(SipCredentials),
    Missing(LineState),
    Ended,
}

impl Actor {
    fn password_key(&self, account_id: &str) -> SecretKey {
        SecretKey::sip_password(&self.issuer, account_id)
    }

    pub(super) async fn apply(&mut self, source: Source) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let desired = plan::desired(&loaded.profile, &self.capabilities);
        let changes = plan::changes(&self.applied, &desired.lines);
        self.entries = desired.entries;
        self.states.retain(|key, _| desired.lines.contains_key(key));
        for change in changes {
            if self.revoked() {
                return;
            }
            match change {
                Change::Remove(key) => {
                    self.remove_line(&key).await;
                    self.discard_credentials(&key).await;
                }
                Change::Apply(key) => {
                    if let Some(line) = desired.lines.get(&key) {
                        self.apply_line(&key, line.clone(), source).await;
                    }
                }
            }
        }
    }

    pub(super) async fn suspend_lines(&mut self) {
        if let Some(loaded) = &self.loaded {
            self.entries = plan::desired(&loaded.profile, &self.capabilities).entries;
        }
        let keys: Vec<String> = self.applied.keys().cloned().collect();
        for key in keys {
            self.remove_line(&key).await;
        }
    }

    async fn remove_line(&mut self, key: &str) {
        match self.engine.remove(key).await {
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

    async fn apply_line(&mut self, key: &str, line: Line, source: Source) {
        let obtained = match source {
            Source::Server => self.fetch_credentials(key).await,
            Source::Cache => self.stored_credentials(key).await,
        };
        let credentials = match obtained {
            Obtained::Ready(credentials) => credentials,
            Obtained::Ended => return,
            Obtained::Missing(state) => {
                if matches!(state, LineState::Refused { .. }) {
                    if self.applied.contains_key(key) {
                        self.remove_line(key).await;
                    }
                    self.discard_credentials(key).await;
                }
                self.states.insert(key.to_owned(), state);
                return;
            }
        };
        if self.revoked() {
            return;
        }
        self.applied.insert(
            key.to_owned(),
            Applied {
                line: line.clone(),
                healthy: false,
            },
        );
        let engine = std::sync::Arc::clone(&self.engine);
        let Some(outcome) = self.preempt(engine.apply(key, &line, credentials)).await else {
            return;
        };
        let state = match outcome {
            Ok(()) => {
                if let Some(applied) = self.applied.get_mut(key) {
                    applied.healthy = true;
                }
                LineState::Active
            }
            Err(error) => LineState::Failed(error.to_string()),
        };
        self.states.insert(key.to_owned(), state);
    }

    async fn fetch_credentials(&mut self, key: &str) -> Obtained {
        let Some(fetched) = self.preempt(self.api.credentials(key)).await else {
            return Obtained::Ended;
        };
        match fetched {
            Ok(response) => self.keep_credentials(key, response).await,
            Err(ApiFailure::SessionEnded) => {
                self.shared.revoke(Cause::SessionEnded);
                Obtained::Ended
            }
            Err(ApiFailure::Refused { status }) => Obtained::Missing(LineState::Refused { status }),
            Err(ApiFailure::Unreachable | ApiFailure::Invalid) => {
                self.stored_credentials(key).await
            }
        }
    }

    async fn keep_credentials(&mut self, key: &str, response: CredentialsResponse) -> Obtained {
        let CredentialsResponse {
            auth_user,
            password,
            realm,
            ..
        } = response;
        let stored = StoredCredential {
            auth_user: auth_user.clone(),
            realm: realm.clone(),
        };
        if let Err(error) = self.cache.remember(key, stored).await {
            self.problem(format!(
                "the credentials of account {key} cannot be recorded: {error}"
            ));
        } else if let Err(error) =
            secrets::save(&self.secrets, self.password_key(key), password.clone()).await
        {
            self.problem(format!(
                "the password of account {key} cannot be stored: {error}"
            ));
        }
        Obtained::Ready(SipCredentials {
            auth_user,
            password,
            realm,
        })
    }

    async fn stored_credentials(&mut self, key: &str) -> Obtained {
        let stored = match self.cache.credential(key).await {
            Ok(Some(stored)) => stored,
            Ok(None) => return Obtained::Missing(LineState::NoCredentials),
            Err(error) => {
                self.problem(format!(
                    "the credentials of account {key} cannot be read: {error}"
                ));
                return Obtained::Missing(LineState::NoCredentials);
            }
        };
        match secrets::load(&self.secrets, self.password_key(key)).await {
            Ok(Some(password)) => Obtained::Ready(SipCredentials {
                auth_user: stored.auth_user,
                password,
                realm: stored.realm,
            }),
            Ok(None) => Obtained::Missing(LineState::NoCredentials),
            Err(error) => {
                self.problem(format!(
                    "the password of account {key} cannot be read: {error}"
                ));
                Obtained::Missing(LineState::NoCredentials)
            }
        }
    }

    async fn discard_credentials(&mut self, key: &str) {
        match secrets::delete(&self.secrets, self.password_key(key)).await {
            Ok(()) => {
                if let Err(error) = self.cache.forget(key).await {
                    self.problem(format!(
                        "the credentials of account {key} cannot be forgotten: {error}"
                    ));
                }
            }
            Err(error) => {
                self.problem(format!(
                    "the password of account {key} cannot be deleted: {error}"
                ));
            }
        }
    }

    pub(super) async fn wipe(&mut self) -> bool {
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
        for key in keys {
            self.remove_line(&key).await;
        }
        complete &= kept.is_empty() && self.applied.is_empty();
        if let Err(error) = self.cache.wipe(kept).await {
            complete = false;
            self.problem(format!("the profile cache cannot be cleared: {error}"));
        }
        self.loaded = None;
        self.entries.clear();
        self.states.clear();
        complete
    }
}
