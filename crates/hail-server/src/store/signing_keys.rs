use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;

use super::{OrgScope, StoreError, column, found, parsed};

macro_rules! columns {
    () => {
        "kid, public_key, secret_ref, status, created_at, retire_after, retired_at, delete_after"
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigningKeyStatus {
    Active,
    Retired,
}

impl SigningKeyStatus {
    fn parse(text: &str) -> Option<SigningKeyStatus> {
        match text {
            "active" => Some(SigningKeyStatus::Active),
            "retired" => Some(SigningKeyStatus::Retired),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigningKey {
    pub kid: String,
    pub public_key: [u8; 32],
    pub secret_ref: String,
    pub status: SigningKeyStatus,
    pub created_at: OffsetDateTime,
    pub retire_after: OffsetDateTime,
    pub retired_at: Option<OffsetDateTime>,
    pub delete_after: Option<OffsetDateTime>,
}

impl SigningKey {
    fn from_row(row: &PgRow) -> Result<SigningKey, StoreError> {
        let public_key: Vec<u8> = column(row, "public_key")?;
        Ok(SigningKey {
            kid: column(row, "kid")?,
            public_key: public_key
                .try_into()
                .map_err(|_| StoreError::Malformed("public_key"))?,
            secret_ref: column(row, "secret_ref")?,
            status: parsed(row, "status", SigningKeyStatus::parse)?,
            created_at: column(row, "created_at")?,
            retire_after: column(row, "retire_after")?,
            retired_at: column(row, "retired_at")?,
            delete_after: column(row, "delete_after")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSigningKey {
    pub kid: String,
    pub public_key: [u8; 32],
    pub secret_ref: String,
    pub created_at: OffsetDateTime,
    pub retire_after: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedKey {
    pub kid: String,
    pub secret_ref: String,
}

pub async fn active<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Option<SigningKey>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from signing_key where org_id = $1 and status = 'active'"
    ))
    .bind(scope.org_id())
    .fetch_optional(db)
    .await?;
    row.as_ref().map(SigningKey::from_row).transpose()
}

pub async fn verifying<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    now: OffsetDateTime,
) -> Result<Vec<SigningKey>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        columns!(),
        " from signing_key where org_id = $1 and (status = 'active' or delete_after > $2) ",
        "order by created_at desc, kid"
    ))
    .bind(scope.org_id())
    .bind(now)
    .fetch_all(db)
    .await?;
    rows.iter().map(SigningKey::from_row).collect()
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<SigningKey>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        columns!(),
        " from signing_key where org_id = $1 order by created_at desc, kid"
    ))
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(SigningKey::from_row).collect()
}

pub async fn insert_active<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &NewSigningKey,
) -> Result<SigningKey, StoreError> {
    let row = sqlx::query(concat!(
        "insert into signing_key (org_id, kid, public_key, secret_ref, status, created_at, retire_after) ",
        "values ($1, $2, $3, $4, 'active', $5, $6) returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(&key.kid)
    .bind(key.public_key.as_slice())
    .bind(&key.secret_ref)
    .bind(key.created_at)
    .bind(key.retire_after)
    .fetch_one(db)
    .await?;
    SigningKey::from_row(&row)
}

pub async fn retire<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    kid: &str,
    retired_at: OffsetDateTime,
    delete_after: OffsetDateTime,
) -> Result<SigningKey, StoreError> {
    let row = sqlx::query(concat!(
        "update signing_key set status = 'retired', retired_at = $3, delete_after = $4 ",
        "where org_id = $1 and kid = $2 and status = 'active' returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(kid)
    .bind(retired_at)
    .bind(delete_after)
    .fetch_optional(db)
    .await?;
    SigningKey::from_row(&found(row)?)
}

pub async fn request_rotation<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    now: OffsetDateTime,
) -> Result<Option<SigningKey>, StoreError> {
    let row = sqlx::query(concat!(
        "update signing_key set retire_after = least(retire_after, $2) ",
        "where org_id = $1 and status = 'active' returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(now)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(SigningKey::from_row).transpose()
}

pub async fn delete_retired<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<RemovedKey>, StoreError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "delete from signing_key where org_id = $1 and status = 'retired' returning kid, secret_ref",
    )
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(kid, secret_ref)| RemovedKey { kid, secret_ref })
        .collect())
}

pub async fn delete_expired<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    now: OffsetDateTime,
) -> Result<Vec<RemovedKey>, StoreError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "delete from signing_key where org_id = $1 and status = 'retired' and delete_after <= $2 \
         returning kid, secret_ref",
    )
    .bind(scope.org_id())
    .bind(now)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(kid, secret_ref)| RemovedKey { kid, secret_ref })
        .collect())
}
