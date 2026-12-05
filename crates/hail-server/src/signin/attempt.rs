use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;

use hail_proto::Secret;
use hail_proto::auth::ClientId;
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    FailureKey, MAX_FAILED_INPUTS, NetworkGroup, SIGN_IN_SUCCEEDED, SigninError, SigninService,
    StepFailure, StepResult, StepSpec, session_expiry,
};
use crate::store::OrgScope;
use crate::store::audit::{self, NewAuditEvent};
use crate::store::signin_sessions::{self, SigninSession, StepChange};
use crate::tokens::codes::{self, CodeParams};

pub struct StepAttempt<'a> {
    pub(super) service: &'a SigninService,
    pub(super) scope: &'a OrgScope,
    pub(super) now: OffsetDateTime,
    pub(super) session: &'a SigninSession,
    pub(super) steps: &'static [StepSpec],
    pub(super) inputs: &'a BTreeMap<String, Secret>,
    pub(super) client_address: Option<IpAddr>,
    pub(super) network: NetworkGroup,
    pub(super) key: Arc<FailureKey>,
}

impl std::fmt::Debug for StepAttempt<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StepAttempt")
            .field("session_id", &self.session.id)
            .field("step", &self.session.step)
            .field("inputs", &self.inputs.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

pub struct LockedSession {
    tx: Transaction<'static, Postgres>,
    pool: PgPool,
    scope: OrgScope,
    now: OffsetDateTime,
    session: SigninSession,
    client_address: Option<IpAddr>,
}

impl<'a> StepAttempt<'a> {
    pub fn service(&self) -> &'a SigninService {
        self.service
    }

    pub fn scope(&self) -> &'a OrgScope {
        self.scope
    }

    pub fn now(&self) -> OffsetDateTime {
        self.now
    }

    pub fn session(&self) -> &'a SigninSession {
        self.session
    }

    pub fn input(&self, name: &str) -> Option<&'a Secret> {
        self.inputs.get(name)
    }

    pub fn network(&self) -> &NetworkGroup {
        &self.network
    }

    pub fn failure_key(&self) -> &FailureKey {
        &self.key
    }

    pub fn audit_allowed(&self, user_id: Uuid) -> bool {
        self.service.audit_allowed(user_id)
    }

    pub fn lock_audit_allowed(&self, user_id: Uuid) -> bool {
        self.service.lock_audit_allowed(user_id)
    }

    pub async fn lock(&self) -> Result<Result<LockedSession, StepResult>, SigninError> {
        let mut tx = self.service.pool().begin().await?;
        let current =
            signin_sessions::lock_active(&mut *tx, self.scope, self.session.id, self.now).await?;
        let Some(current) = current else {
            tx.rollback().await?;
            return Ok(Err(StepResult::Ended));
        };
        if current.step != self.session.step {
            tx.rollback().await?;
            return Ok(Err(
                match self.steps.iter().find(|step| step.id == current.step) {
                    Some(step) => StepResult::Prompt {
                        step,
                        failure: None,
                    },
                    None => StepResult::Ended,
                },
            ));
        }
        Ok(Ok(LockedSession {
            tx,
            pool: self.service.pool().clone(),
            scope: self.scope.clone(),
            now: self.now,
            session: current,
            client_address: self.client_address,
        }))
    }
}

impl LockedSession {
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    pub fn session(&self) -> &SigninSession {
        &self.session
    }

    fn details(&self, extra: Value) -> Value {
        let mut details = Map::new();
        details.insert("method_id".to_owned(), json!(self.session.method_id));
        details.insert("client_id".to_owned(), json!(self.session.client_id));
        details.insert(
            "signin_session".to_owned(),
            json!(self.session.id.to_string()),
        );
        if let Some(address) = self.client_address {
            details.insert("client_address".to_owned(), json!(address.to_string()));
        }
        if let Value::Object(extra) = extra {
            details.extend(extra);
        }
        Value::Object(details)
    }

    pub async fn audit(
        &mut self,
        action: &str,
        user_id: Option<Uuid>,
        extra: Value,
    ) -> Result<(), SigninError> {
        let event = NewAuditEvent {
            actor: user_id.map_or_else(|| "anonymous".to_owned(), |id| format!("user:{id}")),
            action: action.to_owned(),
            target: user_id.map(|id| format!("user:{id}")),
            details: self.details(extra),
        };
        audit::append(&mut *self.tx, &self.scope, &event).await?;
        Ok(())
    }

    pub async fn fail(
        mut self,
        step: &'static StepSpec,
        failure: StepFailure,
    ) -> Result<StepResult, SigninError> {
        let updated = signin_sessions::record_failure(
            &mut *self.tx,
            &self.scope,
            self.session.id,
            self.now,
            session_expiry(self.session.created_at, self.now),
            MAX_FAILED_INPUTS,
        )
        .await?;
        self.tx.commit().await?;
        if updated.finished_at.is_some() {
            return Ok(StepResult::Ended);
        }
        Ok(StepResult::Prompt {
            step,
            failure: Some(failure),
        })
    }

    pub async fn advance(
        mut self,
        step: &'static StepSpec,
        user_id: Uuid,
        credential_changed_at: Option<OffsetDateTime>,
    ) -> Result<StepResult, SigninError> {
        signin_sessions::advance(
            &mut *self.tx,
            &self.scope,
            self.session.id,
            &StepChange {
                step: step.id,
                user_id,
                credential_changed_at,
            },
            self.now,
            session_expiry(self.session.created_at, self.now),
        )
        .await?;
        self.tx.commit().await?;
        Ok(StepResult::Prompt {
            step,
            failure: None,
        })
    }

    pub async fn complete(mut self, user_id: Uuid) -> Result<StepResult, SigninError> {
        let params = CodeParams {
            client_id: ClientId::from(self.session.client_id.clone()),
            user_id,
            code_challenge: self.session.code_challenge.clone(),
            device_id: self.session.device_id.map(|id| id.to_string()),
            redirect_uri: self.session.redirect_uri.clone(),
        };
        let code = codes::issue(&mut *self.tx, &self.scope, self.now, &params).await?;
        signin_sessions::finish(&mut *self.tx, &self.scope, self.session.id, self.now).await?;
        let extra = json!({ "device_id": self.session.device_id.map(|id| id.to_string()) });
        self.audit(SIGN_IN_SUCCEEDED, Some(user_id), extra).await?;
        self.tx.commit().await?;
        Ok(StepResult::Code(code))
    }

    pub async fn deny(mut self) -> Result<StepResult, SigninError> {
        signin_sessions::finish(&mut *self.tx, &self.scope, self.session.id, self.now).await?;
        self.tx.commit().await?;
        Ok(StepResult::Denied)
    }

    pub async fn discard(self) -> Result<StepResult, SigninError> {
        let LockedSession {
            tx,
            pool,
            scope,
            now,
            session,
            ..
        } = self;
        tx.rollback().await?;
        signin_sessions::finish(&pool, &scope, session.id, now).await?;
        Ok(StepResult::Ended)
    }

    pub async fn end(mut self) -> Result<StepResult, SigninError> {
        signin_sessions::finish(&mut *self.tx, &self.scope, self.session.id, self.now).await?;
        self.tx.commit().await?;
        Ok(StepResult::Ended)
    }
}
