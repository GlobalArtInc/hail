mod hasher;
mod policy;

use hail_proto::Secret;
use sqlx::{Acquire, PgExecutor, Postgres};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::store::user_passwords::{self, PasswordRecord};
use crate::store::{OrgScope, StoreError, users};

pub use hasher::{
    ALGORITHM, Check, HashError, HashSettings, HashTicket, MAX_ITERATIONS, MAX_MEMORY_KIB,
    MAX_PARALLELISM, OUTPUT_BYTES, PasswordHasher, Replacement, SALT_BYTES, Verdict,
};
pub use policy::{
    DEFAULT_MAX_BYTES, DEFAULT_MIN_CHARS, PasswordPolicy, PolicyViolation, normalize_username,
};

#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    #[error("the password is empty")]
    Empty,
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

pub fn plaintext(secret: &Secret) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(secret.expose().as_bytes().to_vec())
}

pub async fn set_password<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    user_id: Uuid,
    password: &Secret,
    must_change: bool,
) -> Result<PasswordRecord, PasswordError> {
    if password.expose().is_empty() {
        return Err(PasswordError::Empty);
    }
    let hash = hasher.ticket()?.hash(plaintext(password)).await?;
    let mut tx = db.begin().await?;
    users::set_must_change_password(&mut *tx, scope, user_id, must_change).await?;
    let record = user_passwords::upsert(&mut *tx, scope, user_id, &hash, must_change).await?;
    tx.commit().await?;
    Ok(record)
}

pub async fn verify<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hasher: &PasswordHasher,
    user_id: Uuid,
    password: &Secret,
) -> Result<bool, PasswordError> {
    let Some(record) = user_passwords::find(db, scope, user_id).await? else {
        return Ok(false);
    };
    let check = hasher
        .ticket()?
        .check(record.hash, plaintext(password))
        .await?;
    Ok(check.matches)
}
