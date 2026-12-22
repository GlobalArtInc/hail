use std::future::Future;
use std::sync::Arc;

use hail_core::auth::{Server, Session};
use hail_core::avatar::is_token;
use hail_core::provisioning::{AccountEngine, Provisioning, ProvisioningError, ProvisioningStatus};
use serde_json::Value;

use super::session_end::wiped;
use super::{Actor, Binding, Reply, SessionState, Work};
use crate::error::ErrorCode;
use crate::session::{self, Restored, Stored};
use crate::wire::{ServerWire, SessionKind, SessionWire, UserWire};

impl Actor {
    pub(super) fn begin(&mut self, stored: Stored) {
        match stored {
            Stored::None => self.standalone(),
            Stored::Unreadable => self.session = SessionState::Unrestored,
            Stored::Issuer(issuer) => {
                let core = Arc::clone(&self.core);
                let secrets = Arc::clone(&self.secrets);
                let auth = self.auth.clone();
                self.restoring(session::restore(core, issuer, secrets, auth));
            }
        }
    }

    pub(super) fn retry_restore(&mut self, reply: Reply) {
        self.restore_waiters.push(reply);
        if self.restore.is_some() {
            return;
        }
        let core = Arc::clone(&self.core);
        let secrets = Arc::clone(&self.secrets);
        let auth = self.auth.clone();
        self.restoring(session::reload(core, secrets, auth));
        self.refresh();
    }

    fn restoring(&mut self, restore: impl Future<Output = Restored> + Send + 'static) {
        self.session = SessionState::Restoring;
        let avatars = self.avatars.clone();
        let handle = self.work.spawn(async move {
            let restored = restore.await;
            if matches!(restored, Restored::NoSession) {
                wiped(avatars.wipe()).await;
            }
            Work::Restored(restored)
        });
        self.restore = Some(handle.id());
    }

    pub(super) fn restore_ended(&mut self, restored: Option<Restored>) {
        self.restore = None;
        let outcome = match restored {
            Some(restored) => self.restored(restored),
            None => {
                self.session = SessionState::Unrestored;
                Err(ErrorCode::Failed)
            }
        };
        self.apply_wakes();
        self.sync_device();
        self.refresh();
        for reply in std::mem::take(&mut self.restore_waiters) {
            self.spawn_bound(reply, std::future::ready(outcome.clone()));
        }
    }

    fn standalone(&mut self) {
        self.session = SessionState::None;
        self.bind_standalone();
    }

    pub(super) fn bind_standalone(&mut self) {
        let manual = Arc::clone(&self.manual);
        self.bind(async move {
            if let Err(error) = manual.standalone().await {
                tracing::warn!(%error, "manual accounts could not be enabled without a session");
            }
        });
    }

    pub(super) fn bind(&mut self, binding: impl Future<Output = ()> + Send + 'static) {
        self.bindings.send_modify(|running| *running += 1);
        let done = Binding(self.bindings.clone());
        self.work.spawn(async move {
            binding.await;
            drop(done);
            Work::Bound
        });
    }

    fn restored(&mut self, restored: Restored) -> Result<Value, ErrorCode> {
        let (session, server) = match restored {
            Restored::NoSession => {
                self.standalone();
                return Ok(Value::Null);
            }
            Restored::Unreachable => {
                self.session = SessionState::Unrestored;
                return Err(ErrorCode::Failed);
            }
            Restored::Session { session, server } => (session, server),
        };
        match self.attach(session, &server) {
            Ok(()) => Ok(Value::Null),
            Err(error) => {
                tracing::warn!(%error, "provisioning did not start for the stored session");
                self.session = SessionState::Unrestored;
                Err(ErrorCode::Failed)
            }
        }
    }

    pub(super) fn attach(
        &mut self,
        session: Session,
        server: &Server,
    ) -> Result<(), ProvisioningError> {
        self.open_directory(&session);
        let pictures = session.clone();
        let engine: Arc<dyn AccountEngine> = self.lines.clone();
        let provisioning = Arc::new(Provisioning::start(
            &self.core,
            session,
            engine,
            self.provisioning_config.clone(),
        )?);
        let manual = Arc::clone(&self.manual);
        let followed = Arc::clone(&provisioning);
        self.bind(async move {
            if let Err(error) = manual.follow(&followed).await {
                tracing::warn!(%error, "manual accounts could not follow the session");
            }
        });
        self.provisioning = Some(provisioning);
        self.avatars.bind(pictures);
        self.session_epoch += 1;
        self.session = SessionState::SignedIn {
            server: ServerWire {
                domain: server.domain().to_owned(),
                name: server.name().to_owned(),
                dev_mode: server.dev_mode(),
            },
            issuer: server.issuer().clone(),
        };
        Ok(())
    }

    pub(super) fn user_wire(&self) -> Option<UserWire> {
        if !matches!(self.session, SessionState::SignedIn { .. }) {
            return None;
        }
        let user = self.provisioning.as_ref()?.snapshot().user?;
        Some(UserWire {
            name: user.display_name,
            email: user.email,
            id: user.id,
            avatar: user.avatar.filter(|token| is_token(token)),
        })
    }

    pub(super) fn session_wire(&self) -> SessionWire {
        match &self.session {
            SessionState::None => SessionWire::none(),
            SessionState::PersonalOnly => SessionWire {
                kind: SessionKind::PersonalOnly,
                ..SessionWire::none()
            },
            SessionState::Restoring => signed_in(None, true, false),
            SessionState::Unrestored => signed_in(None, false, false),
            SessionState::SigningOut(server) => signed_in(server.clone(), true, false),
            SessionState::Revoked(server) => signed_in(Some(server.clone()), true, true),
            SessionState::SignedIn { server, .. } => {
                let status = self
                    .provisioning
                    .as_ref()
                    .map(|provisioning| provisioning.snapshot().status);
                let reachable = !matches!(
                    status,
                    Some(ProvisioningStatus::Offline | ProvisioningStatus::GraceExpired)
                );
                let revoked = matches!(status, Some(ProvisioningStatus::Revoked { .. }));
                signed_in(Some(server.clone()), reachable, revoked)
            }
        }
    }
}

fn signed_in(server: Option<ServerWire>, reachable: bool, revoked: bool) -> SessionWire {
    SessionWire {
        kind: SessionKind::SignedIn,
        revoked,
        server,
        reachable,
    }
}
