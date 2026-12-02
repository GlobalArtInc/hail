use std::fmt;

use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, one_affected};

pub type TokenHash = [u8; 32];

#[derive(Clone, PartialEq, Eq)]
pub struct RefreshFamily {
    pub id: Uuid,
    pub session_id: Uuid,
    pub current_hash: TokenHash,
    pub rotated_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for RefreshFamily {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RefreshFamily")
            .field("id", &self.id)
            .field("session_id", &self.session_id)
            .field("current_hash", &"<redacted>")
            .field("rotated_at", &self.rotated_at)
            .field("revoked_at", &self.revoked_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

impl RefreshFamily {
    fn from_row(row: &PgRow) -> Result<RefreshFamily, StoreError> {
        let hash: Vec<u8> = column(row, "current_hash")?;
        Ok(RefreshFamily {
            id: column(row, "id")?,
            session_id: column(row, "session_id")?,
            current_hash: hash
                .try_into()
                .map_err(|_| StoreError::Malformed("current_hash"))?,
            rotated_at: column(row, "rotated_at")?,
            revoked_at: column(row, "revoked_at")?,
            created_at: column(row, "created_at")?,
        })
    }
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    session_id: Uuid,
    hash: &TokenHash,
) -> Result<RefreshFamily, StoreError> {
    let row = sqlx::query(
        "insert into refresh_family (id, org_id, session_id, current_hash) values ($1, $2, $3, $4) \
         returning id, session_id, current_hash, rotated_at, revoked_at, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(session_id)
    .bind(hash.as_slice())
    .fetch_one(db)
    .await?;
    RefreshFamily::from_row(&row)
}

pub async fn find_by_hash<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hash: &TokenHash,
) -> Result<Option<RefreshFamily>, StoreError> {
    let row = sqlx::query(
        "select id, session_id, current_hash, rotated_at, revoked_at, created_at \
         from refresh_family where org_id = $1 and current_hash = $2",
    )
    .bind(scope.org_id())
    .bind(hash.as_slice())
    .fetch_optional(db)
    .await?;
    row.as_ref().map(RefreshFamily::from_row).transpose()
}

pub async fn rotate<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    current: &TokenHash,
    next: &TokenHash,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "update refresh_family set current_hash = $4, rotated_at = now() \
         where org_id = $1 and id = $2 and current_hash = $3 and revoked_at is null",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(current.as_slice())
    .bind(next.as_slice())
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn revoke<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update refresh_family set revoked_at = coalesce(revoked_at, now()) \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .execute(db)
    .await?;
    one_affected(result)
}
