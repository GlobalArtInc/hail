use std::future::Future;
use std::sync::Arc;

use hail_core::Core;
use hail_core::auth::{AuthError, SecretStore};
use hail_core::provisioning::{Provisioning, ProvisioningError, ProvisioningStatus};
use hail_proto::discovery::Issuer;
use serde_json::Value;
use tokio::task::Id;

use super::call_history::purge_after_wipe;
use super::signin::Phase;
use super::{Actor, Reply, SessionState, Work};
use crate::error::ErrorCode;
use crate::session;

struct Ending {
    outcome: Result<Value, ErrorCode>,
    standalone: bool,
}

async fn end_provisioning(
    provisioning: Option<Arc<Provisioning>>,
    core: &Core,
    secrets: Arc<dyn SecretStore>,
    issuer: &Issuer,
) -> Ending {
    let Some(provisioning) = provisioning.and_then(|shared| Arc::try_unwrap(shared).ok()) else {
        tracing::error!(
            "the provisioning of the session is still shared; it ends on this device only"
        );
        return locally(core, secrets, issuer).await;
    };
    let signed_out = provisioning.sign_out().await;
    let outcome = match signed_out {
        Ok(()) => Ok(Value::Null),
        Err(ProvisioningError::WipeIncomplete) => {
            tracing::warn!(
                "some provisioned passwords or lines are left; their removal is retried"
            );
            Ok(Value::Null)
        }
        Err(ProvisioningError::Auth(AuthError::SecretStore(error))) => {
            tracing::warn!(%error, "the refresh token could not be deleted");
            Err(ErrorCode::Failed)
        }
        Err(ProvisioningError::Auth(error)) => {
            tracing::warn!(%error, "the server did not confirm the sign-out; it ended on this device");
            Ok(Value::Null)
        }
        Err(error) => {
            tracing::warn!(%error, "provisioning stopped before the sign-out");
            return locally(core, secrets, issuer).await;
        }
    };
    Ending {
        outcome,
        standalone: false,
    }
}

pub(super) async fn end_signed_in(
    provisioning: Option<Arc<Provisioning>>,
    core: Arc<Core>,
    secrets: Arc<dyn SecretStore>,
    issuer: Issuer,
) -> Work {
    let ending = end_provisioning(provisioning, &core, secrets, &issuer).await;
    let kept = ending.outcome.is_err();
    if !kept {
        session::forget(&core.settings()).await;
    }
    Work::SignedOut {
        outcome: ending.outcome,
        standalone: ending.standalone,
        kept,
    }
}

async fn locally(core: &Core, secrets: Arc<dyn SecretStore>, issuer: &Issuer) -> Ending {
    Ending {
        outcome: session::end_offline(core, secrets, issuer)
            .await
            .map(|()| Value::Null)
            .map_err(|()| ErrorCode::Failed),
        standalone: true,
    }
}

pub(super) async fn wiped(pictures: impl Future<Output = bool>) {
    if !pictures.await {
        tracing::warn!("some cached pictures of the session could not be removed");
    }
}

impl Actor {
    pub(super) fn sign_out(&mut self, reply: Reply) {
        let session = std::mem::replace(&mut self.session, SessionState::SigningOut(None));
        match session {
            SessionState::None | SessionState::PersonalOnly => {
                self.session = session;
                self.answer(reply, Err(ErrorCode::NotSignedIn));
            }
            SessionState::Restoring | SessionState::SigningOut(_) => {
                self.session = session;
                self.answer(reply, Err(ErrorCode::Busy));
            }
            SessionState::Revoked(_) => {
                self.session = SessionState::PersonalOnly;
                self.answer(reply, Ok(Value::Null));
            }
            SessionState::Unrestored => {
                let core = Arc::clone(&self.core);
                let secrets = Arc::clone(&self.secrets);
                let pictures = self.avatars.wipe();
                self.queue(Some(reply), async move {
                    let ended = session::end_stored(core, secrets).await;
                    wiped(pictures).await;
                    Work::SignedOut {
                        kept: ended.is_err(),
                        outcome: ended.map(|()| Value::Null).map_err(|()| ErrorCode::Failed),
                        standalone: true,
                    }
                });
                self.refresh();
            }
            SessionState::SignedIn { server, issuer } => {
                tracing::info!("signing out");
                self.session = SessionState::SigningOut(Some(server));
                if self.signin.in_provisioning() {
                    self.signin.phase = Phase::Address;
                }
                let provisioning = self.provisioning.take();
                let core = Arc::clone(&self.core);
                let secrets = Arc::clone(&self.secrets);
                let pictures = self.avatars.wipe();
                self.queue(Some(reply), async move {
                    let ended = end_signed_in(provisioning, core, secrets, issuer).await;
                    wiped(pictures).await;
                    ended
                });
                self.refresh();
            }
        }
    }

    pub(super) fn signed_out(
        &mut self,
        id: Id,
        outcome: Result<Value, ErrorCode>,
        standalone: bool,
        kept: bool,
    ) {
        if kept {
            self.session = SessionState::Unrestored;
        } else {
            self.session = SessionState::PersonalOnly;
            if standalone {
                self.bind_standalone();
            }
        }
        self.refresh();
        if let Some(reply) = self.pending.remove(&id) {
            let _ = reply.send(outcome);
        }
    }

    pub(super) async fn finish_sign_out(&mut self) {
        if !matches!(self.session, SessionState::SigningOut(_)) {
            return;
        }
        tracing::info!("the client finishes the sign-out before it stops");
        let wait = self.stop_wait;
        let finished = tokio::time::timeout(wait, async {
            while matches!(self.session, SessionState::SigningOut(_)) {
                let Some(joined) = self.work.join_next_with_id().await else {
                    return;
                };
                self.finished(joined);
            }
        })
        .await;
        if finished.is_err() {
            tracing::warn!("the sign-out did not finish in time; the client stops without it");
        }
    }

    pub(super) fn ack_revoked(&mut self, reply: Reply) {
        if matches!(self.session, SessionState::Revoked(_)) {
            self.session = SessionState::PersonalOnly;
            self.answer(reply, Ok(Value::Null));
        } else {
            self.answer(reply, Err(ErrorCode::Refused));
        }
    }

    pub(super) fn observe(&mut self) {
        let Some(status) = self
            .provisioning
            .as_ref()
            .map(|provisioning| provisioning.snapshot().status)
        else {
            return;
        };
        if status != ProvisioningStatus::Starting && self.signin.in_provisioning() {
            self.signin.phase = Phase::Address;
        }
        if !matches!(status, ProvisioningStatus::Revoked { .. }) {
            return;
        }
        let SessionState::SignedIn { server, issuer } = &self.session else {
            return;
        };
        tracing::info!("the server ended the session");
        let issuer = issuer.clone();
        self.session = SessionState::Revoked(server.clone());
        self.provisioning = None;
        let settings = self.core.settings();
        let history = self.core.history();
        let pictures = self.avatars.wipe();
        self.queue(None, async move {
            session::forget(&settings).await;
            purge_after_wipe(&history, &issuer).await;
            wiped(pictures).await;
            Work::Ended
        });
    }
}
