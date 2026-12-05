use hail_proto::Secret;
use hail_proto::auth::ClientId;
use serde_json::json;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::codes::{self, CodeRejection, ExchangeError};
use super::metrics::GRANT_AUTHORIZATION_CODE;
use super::opaque::{self, RandomError};
use super::{GrantError, TokenError, TokenService};
use crate::store::admin_roles::{self, AdminRole};
use crate::store::audit::{self, NewAuditEvent};
use crate::store::refresh_families::TokenHash;
use crate::store::sessions::{self, NewSession};
use crate::store::users::{self, UserStatus};
use crate::store::{OrgScope, StoreError, authorization_codes, console_sessions};

pub const CONSOLE_SESSION_CREATED: &str = "console_session_created";
pub const CONSOLE_SIGN_OUT: &str = "console_sign_out";
const SESSION_REVOKED: &str = "session_revoked";
const SIGN_IN_FAILED: &str = "sign_in_failed";

#[derive(Debug)]
pub struct ConsoleSignIn {
    pub secret: Secret,
    pub session_id: Uuid,
    pub expires_at: OffsetDateTime,
}

pub fn console_secret_hash(secret: &str) -> Option<TokenHash> {
    opaque::is_well_formed(secret).then(|| opaque::hash(secret))
}

pub fn random_secret() -> Result<Secret, RandomError> {
    opaque::generate().map(|(secret, _)| secret)
}

fn event(
    action: &str,
    user_id: Uuid,
    session_id: Uuid,
    details: serde_json::Value,
) -> NewAuditEvent {
    NewAuditEvent {
        actor: format!("user:{user_id}"),
        action: action.to_owned(),
        target: Some(format!("session:{session_id}")),
        details,
    }
}

fn refusal(user_id: Uuid) -> NewAuditEvent {
    NewAuditEvent {
        actor: format!("user:{user_id}"),
        action: SIGN_IN_FAILED.to_owned(),
        target: Some(format!("user:{user_id}")),
        details: json!({ "client_id": ClientId::Console.as_str() }),
    }
}

impl TokenService {
    pub async fn open_console_session(
        &self,
        code: &Secret,
        code_verifier: &Secret,
        redirect_uri: &str,
        lifetime: Duration,
    ) -> Result<ConsoleSignIn, GrantError> {
        let scope = match self.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => {
                return Err(GrantError::Rejected(CodeRejection::Unknown.label()));
            }
            Err(error) => return Err(error.into()),
        };
        let (secret, hash) = opaque::generate()?;
        let now = self.now();
        let mut tx = self.pool().begin().await?;
        let exchanged = codes::exchange(
            &mut tx,
            &scope,
            now,
            &ClientId::Console,
            code,
            code_verifier,
            Some(redirect_uri),
        )
        .await;
        let code = match exchanged {
            Ok(code) => code,
            Err(ExchangeError::Rejected(rejection)) => {
                if rejection.keeps_changes() {
                    tx.commit().await?;
                } else {
                    tx.rollback().await?;
                }
                if rejection == CodeRejection::Reused {
                    self.metrics().reuse(GRANT_AUTHORIZATION_CODE);
                }
                return Err(GrantError::Rejected(rejection.label()));
            }
            Err(ExchangeError::Store(error)) => return Err(error.into()),
        };
        let user_active = users::find_by_id(&mut *tx, &scope, code.user_id)
            .await?
            .is_some_and(|user| user.status == UserStatus::Active);
        if !user_active {
            tx.commit().await?;
            return Err(GrantError::Rejected("user_inactive"));
        }
        let is_admin = admin_roles::roles_of(&mut *tx, &scope, code.user_id)
            .await?
            .contains(&AdminRole::Admin);
        if !is_admin {
            audit::append(&mut *tx, &scope, &refusal(code.user_id)).await?;
            tx.commit().await?;
            return Err(GrantError::Rejected("not_admin"));
        }
        let new_session = NewSession {
            user_id: code.user_id,
            device_id: None,
            client_id: ClientId::Console.as_str().to_owned(),
            expires_at: now + lifetime,
        };
        let session = match sessions::create_at(&mut *tx, &scope, &new_session, now).await {
            Ok(session) => session,
            Err(StoreError::Inactive) => {
                tx.rollback().await?;
                return Err(GrantError::Rejected("inactive"));
            }
            Err(error) => return Err(error.into()),
        };
        console_sessions::attach_secret(&mut *tx, &scope, session.id, &hash).await?;
        authorization_codes::bind_session(&mut *tx, &scope, code.code_id, session.id).await?;
        audit::append(
            &mut *tx,
            &scope,
            &event(
                CONSOLE_SESSION_CREATED,
                session.user_id,
                session.id,
                json!({ "client_id": session.client_id }),
            ),
        )
        .await?;
        tx.commit().await?;
        Ok(ConsoleSignIn {
            secret,
            session_id: session.id,
            expires_at: session.expires_at,
        })
    }

    pub async fn close_console_session(
        &self,
        scope: &OrgScope,
        user_id: Uuid,
        session_id: Uuid,
    ) -> Result<(), TokenError> {
        let mut tx = self.pool().begin().await?;
        sessions::revoke(&mut *tx, scope, session_id).await?;
        audit::append(
            &mut *tx,
            scope,
            &event(
                SESSION_REVOKED,
                user_id,
                session_id,
                json!({
                    "reason": CONSOLE_SIGN_OUT,
                    "client_id": ClientId::Console.as_str(),
                    "device_id": null,
                }),
            ),
        )
        .await?;
        tx.commit().await?;
        self.metrics().revoked();
        Ok(())
    }
}
