use hail_proto::credentials::CredentialsResponse;

use crate::auth::SecretKey;
use crate::auth::secrets;
use crate::provisioning::actor::{Actor, Source};
use crate::provisioning::api::ApiFailure;
use crate::provisioning::cache::StoredCredential;
use crate::provisioning::engine::{Line, SipCredentials};
use crate::provisioning::identity;
use crate::provisioning::plan::{self, Applied, Change};
use crate::provisioning::state::{Cause, LineState};

enum Obtained {
    Ready {
        credentials: SipCredentials,
        current: bool,
    },
    Missing(LineState),
    Moved,
    Ended,
}

fn matches_digest(computed: Option<String>, stored: &str) -> bool {
    !stored.is_empty() && computed.is_some_and(|digest| digest == stored)
}

impl Actor {
    pub(super) fn password_key(&self, account_id: &str) -> SecretKey {
        SecretKey::sip_password(&self.issuer, account_id)
    }

    pub(super) async fn apply(&mut self, source: Source) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let desired = plan::desired(&loaded.profile, &self.capabilities);
        self.asked = None;
        let changes = plan::changes(&self.applied, &desired.lines);
        self.entries = desired.entries;
        self.states.retain(|key, _| desired.lines.contains_key(key));
        for change in changes {
            if self.revoked() {
                return;
            }
            match change {
                Change::Remove(key) => {
                    self.remove_lines(vec![key.clone()]).await;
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
        self.remove_lines(keys).await;
    }

    async fn apply_line(&mut self, key: &str, line: Line, source: Source) {
        let obtained = match source {
            Source::Server => self.credentials_for(key, &line).await,
            Source::Cache => self.stored_credentials(key, &line).await,
        };
        let (credentials, current) = match obtained {
            Obtained::Ready {
                credentials,
                current,
            } => (credentials, current),
            Obtained::Ended => return,
            Obtained::Moved => {
                self.problem(format!(
                    "account {key} waits for credentials fetched for its current server"
                ));
                if self.applied.contains_key(key) {
                    self.remove_lines(vec![key.to_owned()]).await;
                }
                self.states.insert(key.to_owned(), LineState::NoCredentials);
                return;
            }
            Obtained::Missing(state) => {
                if matches!(state, LineState::Refused { .. }) {
                    if self.applied.contains_key(key) {
                        self.remove_lines(vec![key.to_owned()]).await;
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
        if !current {
            self.problem(format!(
                "account {key} changed and keeps its earlier credentials until new ones arrive"
            ));
            let unchanged = self
                .applied
                .get(key)
                .is_some_and(|applied| applied.healthy && applied.stale && applied.line == line);
            if unchanged {
                return;
            }
        }
        self.applied.insert(
            key.to_owned(),
            Applied {
                line: line.clone(),
                healthy: false,
                stale: !current,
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

    async fn credentials_for(&mut self, key: &str, line: &Line) -> Obtained {
        let unchanged = self
            .applied
            .get(key)
            .is_some_and(|current| current.line.account == line.account);
        if unchanged
            && let Obtained::Ready {
                credentials,
                current: true,
            } = self.stored_credentials(key, line).await
        {
            return Obtained::Ready {
                credentials,
                current: true,
            };
        }
        self.fetch_credentials(key, line).await
    }

    async fn fetch_credentials(&mut self, key: &str, line: &Line) -> Obtained {
        let mode = line.account.credential_mode;
        let Some(fetched) = self.preempt(self.api.credentials(key, mode)).await else {
            return Obtained::Ended;
        };
        match fetched {
            Ok(response) => self.keep_credentials(key, line, response).await,
            Err(ApiFailure::SessionEnded) => {
                self.shared.revoke(Cause::SessionEnded);
                Obtained::Ended
            }
            Err(ApiFailure::Refused { status }) => Obtained::Missing(LineState::Refused { status }),
            Err(ApiFailure::Unreachable { retry_after }) => {
                self.asked = self.asked.max(retry_after);
                self.stored_credentials(key, line).await
            }
            Err(ApiFailure::Rejected { status }) => {
                self.problem(format!(
                    "the credentials of account {key} were not delivered: HTTP {status}"
                ));
                self.stored_credentials(key, line).await
            }
            Err(ApiFailure::Invalid) => self.stored_credentials(key, line).await,
        }
    }

    async fn keep_credentials(
        &mut self,
        key: &str,
        line: &Line,
        response: CredentialsResponse,
    ) -> Obtained {
        let CredentialsResponse {
            auth_user,
            password,
            realm,
            ..
        } = response;
        let pending = StoredCredential {
            auth_user: auth_user.clone(),
            realm: realm.clone(),
            account_digest: String::new(),
            registrar_digest: String::new(),
        };
        if let Err(error) = self.cache.remember(key, pending).await {
            self.problem(format!(
                "the credentials of account {key} cannot be recorded: {error}"
            ));
        } else if let Err(error) =
            secrets::save(&self.secrets, self.password_key(key), password.clone()).await
        {
            self.problem(format!(
                "the password of account {key} cannot be stored: {error}"
            ));
        } else {
            let stored = StoredCredential {
                auth_user: auth_user.clone(),
                realm: realm.clone(),
                account_digest: plan::account_digest(&line.account).unwrap_or_default(),
                registrar_digest: identity::registrar_digest(&line.account).unwrap_or_default(),
            };
            if let Err(error) = self.cache.remember(key, stored).await {
                self.problem(format!(
                    "the credentials of account {key} cannot be recorded: {error}"
                ));
            }
        }
        Obtained::Ready {
            credentials: SipCredentials {
                auth_user,
                password,
                realm,
            },
            current: true,
        }
    }

    async fn stored_credentials(&mut self, key: &str, line: &Line) -> Obtained {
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
        let current = matches_digest(plan::account_digest(&line.account), &stored.account_digest);
        if !current
            && !matches_digest(
                identity::registrar_digest(&line.account),
                &stored.registrar_digest,
            )
        {
            return Obtained::Moved;
        }
        match secrets::load(&self.secrets, self.password_key(key)).await {
            Ok(Some(password)) => Obtained::Ready {
                current,
                credentials: SipCredentials {
                    auth_user: stored.auth_user,
                    password,
                    realm: stored.realm,
                },
            },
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
}
