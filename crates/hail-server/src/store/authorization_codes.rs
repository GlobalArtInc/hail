use std::fmt;

use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::refresh_families::TokenHash;
use super::{OrgScope, StoreError, column, one_affected};

macro_rules! columns {
    () => {
        "id, client_id, user_id, code_challenge, device_id, redirect_uri, created_at, expires_at, \
         consumed_at, failed_attempts, session_id"
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationCode {
    pub id: Uuid,
    pub client_id: String,
    pub user_id: Uuid,
    pub code_challenge: String,
    pub device_id: Option<Uuid>,
    pub redirect_uri: Option<String>,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    pub consumed_at: Option<OffsetDateTime>,
    pub failed_attempts: i32,
    pub session_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeMatch<'a> {
    pub client_id: &'a str,
    pub redirect_uri: Option<&'a str>,
    pub code_challenge: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedAttempt {
    pub attempts: i32,
    pub burned: bool,
}

impl AuthorizationCode {
    fn from_row(row: &PgRow) -> Result<AuthorizationCode, StoreError> {
        Ok(AuthorizationCode {
            id: column(row, "id")?,
            client_id: column(row, "client_id")?,
            user_id: column(row, "user_id")?,
            code_challenge: column(row, "code_challenge")?,
            device_id: column(row, "device_id")?,
            redirect_uri: column(row, "redirect_uri")?,
            created_at: column(row, "created_at")?,
            expires_at: column(row, "expires_at")?,
            consumed_at: column(row, "consumed_at")?,
            failed_attempts: column(row, "failed_attempts")?,
            session_id: column(row, "session_id")?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct NewAuthorizationCode {
    pub hash: TokenHash,
    pub client_id: String,
    pub user_id: Uuid,
    pub code_challenge: String,
    pub device_id: Option<Uuid>,
    pub redirect_uri: Option<String>,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

impl fmt::Debug for NewAuthorizationCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewAuthorizationCode")
            .field("hash", &"<redacted>")
            .field("client_id", &self.client_id)
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("redirect_uri", &self.redirect_uri)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

pub async fn insert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    code: &NewAuthorizationCode,
) -> Result<Uuid, StoreError> {
    let id: Uuid = sqlx::query_scalar(
        "insert into authorization_code (id, org_id, hash, client_id, user_id, code_challenge, \
         device_id, redirect_uri, created_at, expires_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) returning id",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(code.hash.as_slice())
    .bind(&code.client_id)
    .bind(code.user_id)
    .bind(&code.code_challenge)
    .bind(code.device_id)
    .bind(&code.redirect_uri)
    .bind(code.created_at)
    .bind(code.expires_at)
    .fetch_one(db)
    .await?;
    Ok(id)
}

pub async fn consume<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hash: &TokenHash,
    now: OffsetDateTime,
    expected: &CodeMatch<'_>,
) -> Result<Option<AuthorizationCode>, StoreError> {
    let row = sqlx::query(concat!(
        "update authorization_code set consumed_at = $3 ",
        "where org_id = $1 and hash = $2 and consumed_at is null and expires_at > $3 ",
        "and client_id = $4 and redirect_uri is not distinct from $5 and code_challenge = $6 ",
        "returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(hash.as_slice())
    .bind(now)
    .bind(expected.client_id)
    .bind(expected.redirect_uri)
    .bind(expected.code_challenge)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(AuthorizationCode::from_row).transpose()
}

pub async fn record_failure<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    now: OffsetDateTime,
    limit: i32,
) -> Result<Option<FailedAttempt>, StoreError> {
    let row: Option<(i32, bool)> = sqlx::query_as(
        "update authorization_code set failed_attempts = failed_attempts + 1, \
         consumed_at = case when failed_attempts + 1 >= $4 then $3 else consumed_at end \
         where org_id = $1 and id = $2 and consumed_at is null and expires_at > $3 \
         returning failed_attempts, consumed_at is not null",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(now)
    .bind(limit)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(attempts, burned)| FailedAttempt { attempts, burned }))
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hash: &TokenHash,
) -> Result<Option<AuthorizationCode>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from authorization_code where org_id = $1 and hash = $2"
    ))
    .bind(scope.org_id())
    .bind(hash.as_slice())
    .fetch_optional(db)
    .await?;
    row.as_ref().map(AuthorizationCode::from_row).transpose()
}

pub async fn bind_session<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    session_id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update authorization_code set session_id = $3 \
         where org_id = $1 and id = $2 and consumed_at is not null and session_id is null",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(session_id)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn delete_unused_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from authorization_code where org_id = $1 and user_id = $2 and consumed_at is null",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn delete_expired<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    before: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result =
        sqlx::query("delete from authorization_code where org_id = $1 and expires_at < $2")
            .bind(scope.org_id())
            .bind(before)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}
