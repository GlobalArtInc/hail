use std::fmt;

use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column};

macro_rules! columns {
    () => {
        "user_id, hash, must_change, changed_at, created_at"
    };
}

#[derive(Clone, PartialEq, Eq)]
pub struct PasswordRecord {
    pub user_id: Uuid,
    pub hash: String,
    pub must_change: bool,
    pub changed_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for PasswordRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PasswordRecord")
            .field("user_id", &self.user_id)
            .field("hash", &"<redacted>")
            .field("must_change", &self.must_change)
            .field("changed_at", &self.changed_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

impl PasswordRecord {
    fn from_row(row: &PgRow) -> Result<PasswordRecord, StoreError> {
        Ok(PasswordRecord {
            user_id: column(row, "user_id")?,
            hash: column(row, "hash")?,
            must_change: column(row, "must_change")?,
            changed_at: column(row, "changed_at")?,
            created_at: column(row, "created_at")?,
        })
    }
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<PasswordRecord>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from user_password where org_id = $1 and user_id = $2"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(PasswordRecord::from_row).transpose()
}

pub async fn find_for_share<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<PasswordRecord>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from user_password where org_id = $1 and user_id = $2 for share"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(PasswordRecord::from_row).transpose()
}

pub async fn find_for_update<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<PasswordRecord>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from user_password where org_id = $1 and user_id = $2 for update"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(PasswordRecord::from_row).transpose()
}

pub async fn upsert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    hash: &str,
    must_change: bool,
) -> Result<PasswordRecord, StoreError> {
    let row = sqlx::query(concat!(
        "insert into user_password (org_id, user_id, hash, must_change, changed_at) ",
        "values ($1, $2, $3, $4, clock_timestamp()) ",
        "on conflict (org_id, user_id) do update set hash = excluded.hash, ",
        "must_change = excluded.must_change, changed_at = excluded.changed_at returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .bind(hash)
    .bind(must_change)
    .fetch_one(db)
    .await?;
    PasswordRecord::from_row(&row)
}

pub async fn change<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    verified_changed_at: OffsetDateTime,
    hash: &str,
) -> Result<Option<PasswordRecord>, StoreError> {
    let row = sqlx::query(concat!(
        "update user_password set hash = $4, must_change = false, changed_at = clock_timestamp() ",
        "where org_id = $1 and user_id = $2 and changed_at = $3 returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .bind(verified_changed_at)
    .bind(hash)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(PasswordRecord::from_row).transpose()
}

pub async fn rehash<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    previous_hash: &str,
    hash: &str,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "update user_password set hash = $4 where org_id = $1 and user_id = $2 and hash = $3",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(previous_hash)
    .bind(hash)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
