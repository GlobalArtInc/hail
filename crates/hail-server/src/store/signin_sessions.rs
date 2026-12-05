use std::fmt;

use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::refresh_families::TokenHash;
use super::{OrgScope, StoreError, column, one_affected};

macro_rules! columns {
    () => {
        "id, method_id, user_id, step, client_id, code_challenge, device_id, \
         credential_changed_at, failed_inputs, created_at, last_used_at, expires_at, finished_at, \
         redirect_uri, state"
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigninSession {
    pub id: Uuid,
    pub method_id: String,
    pub user_id: Option<Uuid>,
    pub step: String,
    pub client_id: String,
    pub code_challenge: String,
    pub device_id: Option<Uuid>,
    pub credential_changed_at: Option<OffsetDateTime>,
    pub failed_inputs: i32,
    pub created_at: OffsetDateTime,
    pub last_used_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    pub finished_at: Option<OffsetDateTime>,
    pub redirect_uri: Option<String>,
    pub state: Option<String>,
}

impl SigninSession {
    pub fn is_active(&self, now: OffsetDateTime) -> bool {
        self.finished_at.is_none() && now < self.expires_at
    }

    fn from_row(row: &PgRow) -> Result<SigninSession, StoreError> {
        Ok(SigninSession {
            id: column(row, "id")?,
            method_id: column(row, "method_id")?,
            user_id: column(row, "user_id")?,
            step: column(row, "step")?,
            client_id: column(row, "client_id")?,
            code_challenge: column(row, "code_challenge")?,
            device_id: column(row, "device_id")?,
            credential_changed_at: column(row, "credential_changed_at")?,
            failed_inputs: column(row, "failed_inputs")?,
            created_at: column(row, "created_at")?,
            last_used_at: column(row, "last_used_at")?,
            expires_at: column(row, "expires_at")?,
            finished_at: column(row, "finished_at")?,
            redirect_uri: column(row, "redirect_uri")?,
            state: column(row, "state")?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct BrowserBinding {
    pub redirect_uri: String,
    pub state: String,
    pub csrf_hash: TokenHash,
}

impl fmt::Debug for BrowserBinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserBinding")
            .field("redirect_uri", &self.redirect_uri)
            .field("state", &self.state)
            .field("csrf_hash", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct NewSigninSession {
    pub hash: TokenHash,
    pub method_id: String,
    pub step: String,
    pub client_id: String,
    pub code_challenge: String,
    pub device_id: Option<Uuid>,
    pub browser: Option<BrowserBinding>,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

impl fmt::Debug for NewSigninSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewSigninSession")
            .field("hash", &"<redacted>")
            .field("method_id", &self.method_id)
            .field("step", &self.step)
            .field("client_id", &self.client_id)
            .field("device_id", &self.device_id)
            .field("browser", &self.browser)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepChange<'a> {
    pub step: &'a str,
    pub user_id: Uuid,
    pub credential_changed_at: Option<OffsetDateTime>,
}

pub async fn insert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    session: &NewSigninSession,
) -> Result<SigninSession, StoreError> {
    let browser = session.browser.as_ref();
    let row = sqlx::query(concat!(
        "insert into signin_session (id, org_id, session_hash, method_id, step, client_id, ",
        "code_challenge, device_id, created_at, last_used_at, expires_at, ",
        "redirect_uri, state, csrf_hash) ",
        "values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9, $10, $11, $12, $13) returning ",
        columns!()
    ))
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(session.hash.as_slice())
    .bind(&session.method_id)
    .bind(&session.step)
    .bind(&session.client_id)
    .bind(&session.code_challenge)
    .bind(session.device_id)
    .bind(session.created_at)
    .bind(session.expires_at)
    .bind(browser.map(|browser| browser.redirect_uri.as_str()))
    .bind(browser.map(|browser| browser.state.as_str()))
    .bind(browser.map(|browser| browser.csrf_hash.as_slice()))
    .fetch_one(db)
    .await?;
    SigninSession::from_row(&row)
}

pub async fn find_by_hash<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hash: &TokenHash,
) -> Result<Option<SigninSession>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from signin_session where org_id = $1 and session_hash = $2"
    ))
    .bind(scope.org_id())
    .bind(hash.as_slice())
    .fetch_optional(db)
    .await?;
    row.as_ref().map(SigninSession::from_row).transpose()
}

pub async fn lock_active<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    now: OffsetDateTime,
) -> Result<Option<SigninSession>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from signin_session where org_id = $1 and id = $2 ",
        "and finished_at is null and expires_at > $3 for update"
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(now)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(SigninSession::from_row).transpose()
}

pub async fn record_failure<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    now: OffsetDateTime,
    expires_at: OffsetDateTime,
    limit: i32,
) -> Result<SigninSession, StoreError> {
    let row = sqlx::query(concat!(
        "update signin_session set failed_inputs = least(failed_inputs + 1, $5), ",
        "last_used_at = $3, expires_at = $4, ",
        "finished_at = case when failed_inputs + 1 >= $5 then $3 else finished_at end ",
        "where org_id = $1 and id = $2 and finished_at is null returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(now)
    .bind(expires_at)
    .bind(limit)
    .fetch_optional(db)
    .await?;
    SigninSession::from_row(&super::found(row)?)
}

pub async fn advance<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    change: &StepChange<'_>,
    now: OffsetDateTime,
    expires_at: OffsetDateTime,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update signin_session set step = $3, user_id = $4, credential_changed_at = $5, \
         last_used_at = $6, expires_at = $7 \
         where org_id = $1 and id = $2 and finished_at is null",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(change.step)
    .bind(change.user_id)
    .bind(change.credential_changed_at)
    .bind(now)
    .bind(expires_at)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn rotate_csrf<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    presented: &TokenHash,
    next: &TokenHash,
    now: OffsetDateTime,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "update signin_session set csrf_hash = $4 \
         where org_id = $1 and id = $2 and csrf_hash = $3 \
         and finished_at is null and expires_at > $5",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(presented.as_slice())
    .bind(next.as_slice())
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn finish<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    now: OffsetDateTime,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "update signin_session set finished_at = $3 \
         where org_id = $1 and id = $2 and finished_at is null",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete_inactive<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    now: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from signin_session where org_id = $1 \
         and (finished_at is not null or expires_at <= $2)",
    )
    .bind(scope.org_id())
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
