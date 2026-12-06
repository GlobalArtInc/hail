mod hasher;
pub mod method;
mod policy;

use hail_proto::Secret;
use serde_json::{Map, Value, json};
use sqlx::{Acquire, PgExecutor, PgPool, Postgres};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::signin::FailureKey;
use crate::store::audit::{self, AuditActor, NewAuditEvent};
use crate::store::user_passwords::{self, PasswordRecord};
use crate::store::{
    OrgScope, StoreError, authorization_codes, known_networks, sessions, signin_failures, users,
};

pub use hasher::{
    ALGORITHM, Check, HashCall, HashError, HashHook, HashSettings, HashTicket, MAX_ITERATIONS,
    MAX_MEMORY_KIB, MAX_PARALLELISM, MAX_WORK, OUTPUT_BYTES, PasswordHasher, Replacement,
    SALT_BYTES, Verdict, within_limits,
};
pub use policy::{
    DEFAULT_MAX_BYTES, DEFAULT_MIN_CHARS, PasswordPolicy, PolicyViolation, normalize_password,
    normalize_username,
};

pub const PASSWORD_RESET: &str = "password_reset";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyCheck<'a> {
    Enforce(&'a PasswordPolicy),
    Skip,
}

#[derive(Debug, Clone, Copy)]
pub struct Reset<'a> {
    pub user_id: Uuid,
    pub password: &'a Secret,
    pub must_change: bool,
    pub policy: PolicyCheck<'a>,
    pub actor: AuditActor,
    pub end_sessions: bool,
    pub context: Option<&'a Map<String, Value>>,
}

#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    #[error("the password is empty")]
    Empty,
    #[error("the password breaks the password policy ({})", .0.label())]
    Policy(PolicyViolation),
    #[error("the user does not exist")]
    UnknownUser,
    #[error(transparent)]
    Hash(#[from] HashError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for PasswordError {
    fn from(error: sqlx::Error) -> PasswordError {
        PasswordError::Store(error.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordReset {
    pub record: PasswordRecord,
    pub revoked_sessions: u64,
    pub deleted_codes: u64,
    pub forgotten_networks: u64,
}

pub fn plaintext(secret: &Secret) -> Zeroizing<Vec<u8>> {
    let normalized = normalize_password(secret.expose());
    Zeroizing::new(normalized.as_bytes().to_vec())
}

fn non_blank(password: &Secret) -> Result<Zeroizing<Vec<u8>>, PasswordError> {
    let normalized = plaintext(password);
    if normalized.iter().all(u8::is_ascii_whitespace) {
        return Err(PasswordError::Empty);
    }
    Ok(normalized)
}

pub async fn set_password<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    user_id: Uuid,
    password: &Secret,
    must_change: bool,
) -> Result<PasswordRecord, PasswordError> {
    let normalized = non_blank(password)?;
    let hash = hasher.ticket()?.hash(normalized).await?;
    let mut tx = db.begin().await?;
    let record = user_passwords::upsert(&mut *tx, scope, user_id, &hash, must_change).await?;
    users::set_must_change_password(&mut *tx, scope, user_id, must_change).await?;
    tx.commit().await?;
    Ok(record)
}

pub async fn reset_password(
    db: &PgPool,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    failure_key: &FailureKey,
    reset: Reset<'_>,
) -> Result<PasswordReset, PasswordError> {
    reset_password_keeping(db, scope, hasher, failure_key, reset, None).await
}

pub async fn reset_password_keeping(
    db: &PgPool,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    failure_key: &FailureKey,
    reset: Reset<'_>,
    keep_session: Option<Uuid>,
) -> Result<PasswordReset, PasswordError> {
    let Reset {
        user_id,
        password,
        must_change,
        policy,
        actor,
        end_sessions,
        context,
    } = reset;
    let user = users::find_by_id(db, scope, user_id)
        .await?
        .ok_or(PasswordError::UnknownUser)?;
    if let PolicyCheck::Enforce(policy) = policy {
        policy
            .check(&normalize_password(password.expose()), &user.email)
            .map_err(PasswordError::Policy)?;
    }
    let name_key = failure_key.name(scope, &normalize_username(&user.email));
    let normalized = non_blank(password)?;
    let hash = hasher.ticket()?.hash(normalized).await?;
    let mut tx = db.begin().await?;
    let record = user_passwords::upsert(&mut *tx, scope, user_id, &hash, must_change).await?;
    let deleted_codes =
        authorization_codes::delete_unused_for_user(&mut *tx, scope, user_id).await?;
    users::set_must_change_password(&mut *tx, scope, user_id, must_change).await?;
    let revoked_sessions = if end_sessions {
        sessions::revoke_for_user_except(&mut *tx, scope, user_id, keep_session).await?
    } else {
        0
    };
    signin_failures::clear(&mut *tx, scope, &name_key).await?;
    let forgotten_networks = known_networks::delete_for_user(&mut *tx, scope, user_id).await?;
    let mut details = context.cloned().unwrap_or_default();
    details.extend([
        ("must_change".to_owned(), json!(must_change)),
        (
            "policy_checked".to_owned(),
            json!(matches!(policy, PolicyCheck::Enforce(_))),
        ),
        ("revoked_sessions".to_owned(), json!(revoked_sessions)),
        ("deleted_codes".to_owned(), json!(deleted_codes)),
        ("forgotten_networks".to_owned(), json!(forgotten_networks)),
    ]);
    audit::append(
        &mut *tx,
        scope,
        &NewAuditEvent {
            actor: actor.to_string(),
            action: PASSWORD_RESET.to_owned(),
            target: Some(format!("user:{user_id}")),
            details: Value::Object(details),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(PasswordReset {
        record,
        revoked_sessions,
        deleted_codes,
        forgotten_networks,
    })
}

pub async fn verify<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    user_id: Uuid,
    password: &Secret,
) -> Result<bool, PasswordError> {
    let record = user_passwords::find(db, scope, user_id).await?;
    let ticket = hasher.ticket()?;
    match record {
        Some(record) => Ok(ticket
            .check(record.hash, plaintext(password))
            .await?
            .matches),
        None => Ok(ticket.verify(None, plaintext(password)).await?.matches),
    }
}
