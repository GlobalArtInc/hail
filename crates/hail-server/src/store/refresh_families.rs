use std::fmt;

use sqlx::postgres::PgRow;
use sqlx::{Acquire, PgConnection, PgExecutor, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

use super::events::{self, RevokedSession};
use super::{OrgScope, StoreError, column, found, one_affected, parsed};

pub type TokenHash = [u8; 32];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshFamily {
    pub id: Uuid,
    pub session_id: Uuid,
    pub created_at: OffsetDateTime,
    pub last_rotated_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
}

impl RefreshFamily {
    fn from_row(row: &PgRow) -> Result<RefreshFamily, StoreError> {
        Ok(RefreshFamily {
            id: column(row, "id")?,
            session_id: column(row, "session_id")?,
            created_at: column(row, "created_at")?,
            last_rotated_at: column(row, "last_rotated_at")?,
            revoked_at: column(row, "revoked_at")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenStatus {
    Current,
    Rotated,
}

impl TokenStatus {
    fn parse(text: &str) -> Option<TokenStatus> {
        match text {
            "current" => Some(TokenStatus::Current),
            "rotated" => Some(TokenStatus::Rotated),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct RefreshToken {
    pub id: Uuid,
    pub family_id: Uuid,
    pub hash: TokenHash,
    pub generation: i32,
    pub status: TokenStatus,
    pub created_at: OffsetDateTime,
    pub rotated_at: Option<OffsetDateTime>,
}

impl fmt::Debug for RefreshToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RefreshToken")
            .field("id", &self.id)
            .field("family_id", &self.family_id)
            .field("hash", &"<redacted>")
            .field("generation", &self.generation)
            .field("status", &self.status)
            .field("created_at", &self.created_at)
            .field("rotated_at", &self.rotated_at)
            .finish()
    }
}

impl RefreshToken {
    fn from_row(row: &PgRow) -> Result<RefreshToken, StoreError> {
        let hash: Vec<u8> = column(row, "hash")?;
        Ok(RefreshToken {
            id: column(row, "id")?,
            family_id: column(row, "family_id")?,
            hash: hash.try_into().map_err(|_| StoreError::Malformed("hash"))?,
            generation: column(row, "generation")?,
            status: parsed(row, "status", TokenStatus::parse)?,
            created_at: column(row, "created_at")?,
            rotated_at: column(row, "rotated_at")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotateOutcome {
    Rotated { family_id: Uuid },
    ReuseDetected { family_id: Uuid },
    Unknown,
    Revoked,
}

pub async fn create<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    session_id: Uuid,
    hash: &TokenHash,
) -> Result<RefreshFamily, StoreError> {
    let mut tx = db.begin().await?;
    let live: Option<bool> = sqlx::query_scalar(
        "select revoked_at is null and expires_at > now() from session \
         where org_id = $1 and id = $2 for share",
    )
    .bind(scope.org_id())
    .bind(session_id)
    .fetch_optional(&mut *tx)
    .await?;
    if !found(live)? {
        return Err(StoreError::Inactive);
    }
    let row = sqlx::query(
        "insert into refresh_family (id, org_id, session_id) values ($1, $2, $3) \
         returning id, session_id, created_at, last_rotated_at, revoked_at",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(session_id)
    .fetch_one(&mut *tx)
    .await?;
    let family = RefreshFamily::from_row(&row)?;
    insert_token(&mut tx, scope, family.id, hash, 0).await?;
    tx.commit().await?;
    Ok(family)
}

async fn insert_token(
    connection: &mut PgConnection,
    scope: &OrgScope,
    family_id: Uuid,
    hash: &TokenHash,
    generation: i32,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into refresh_token (id, org_id, family_id, hash, generation, status) \
         values ($1, $2, $3, $4, $5, 'current')",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(family_id)
    .bind(hash.as_slice())
    .bind(generation)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<RefreshFamily>, StoreError> {
    let row = sqlx::query(
        "select id, session_id, created_at, last_rotated_at, revoked_at from refresh_family \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(RefreshFamily::from_row).transpose()
}

pub async fn find_by_token<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hash: &TokenHash,
) -> Result<Option<RefreshFamily>, StoreError> {
    let row = sqlx::query(
        "select f.id, f.session_id, f.created_at, f.last_rotated_at, f.revoked_at \
         from refresh_token t join refresh_family f on f.org_id = t.org_id and f.id = t.family_id \
         where t.org_id = $1 and t.hash = $2",
    )
    .bind(scope.org_id())
    .bind(hash.as_slice())
    .fetch_optional(db)
    .await?;
    row.as_ref().map(RefreshFamily::from_row).transpose()
}

pub async fn tokens<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    family_id: Uuid,
) -> Result<Vec<RefreshToken>, StoreError> {
    let rows = sqlx::query(
        "select id, family_id, hash, generation, status, created_at, rotated_at from refresh_token \
         where org_id = $1 and family_id = $2 order by generation",
    )
    .bind(scope.org_id())
    .bind(family_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(RefreshToken::from_row).collect()
}

pub async fn rotate<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    presented: &TokenHash,
    next: &TokenHash,
) -> Result<RotateOutcome, StoreError> {
    let mut tx = db.begin().await?;
    let owner: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select f.id, f.session_id from refresh_token t \
         join refresh_family f on f.org_id = t.org_id and f.id = t.family_id \
         where t.org_id = $1 and t.hash = $2",
    )
    .bind(scope.org_id())
    .bind(presented.as_slice())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((family_id, session_id)) = owner else {
        return Ok(RotateOutcome::Unknown);
    };
    let session_live: bool = sqlx::query_scalar(
        "select revoked_at is null and expires_at > now() from session \
         where org_id = $1 and id = $2 for no key update",
    )
    .bind(scope.org_id())
    .bind(session_id)
    .fetch_one(&mut *tx)
    .await?;
    let family_live: bool = sqlx::query_scalar(
        "select revoked_at is null from refresh_family where org_id = $1 and id = $2 for update",
    )
    .bind(scope.org_id())
    .bind(family_id)
    .fetch_one(&mut *tx)
    .await?;
    if !session_live || !family_live {
        return Ok(RotateOutcome::Revoked);
    }
    let token: (Uuid, String, i32) = sqlx::query_as(
        "select id, status, generation from refresh_token where org_id = $1 and hash = $2",
    )
    .bind(scope.org_id())
    .bind(presented.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    let (token_id, status, generation) = token;
    let outcome = match TokenStatus::parse(&status) {
        Some(TokenStatus::Current) => {
            sqlx::query(
                "update refresh_token set status = 'rotated', rotated_at = clock_timestamp() \
                 where org_id = $1 and id = $2 and status = 'current'",
            )
            .bind(scope.org_id())
            .bind(token_id)
            .execute(&mut *tx)
            .await?;
            insert_token(&mut tx, scope, family_id, next, generation + 1).await?;
            sqlx::query(
                "update refresh_family set last_rotated_at = clock_timestamp() \
                 where org_id = $1 and id = $2",
            )
            .bind(scope.org_id())
            .bind(family_id)
            .execute(&mut *tx)
            .await?;
            RotateOutcome::Rotated { family_id }
        }
        Some(TokenStatus::Rotated) => {
            let revoked: Option<Uuid> = sqlx::query_scalar(
                "update session set revoked_at = clock_timestamp() \
                 where org_id = $1 and id = $2 and revoked_at is null returning user_id",
            )
            .bind(scope.org_id())
            .bind(session_id)
            .fetch_optional(&mut *tx)
            .await?;
            sqlx::query(
                "update refresh_family set revoked_at = clock_timestamp() \
                 where org_id = $1 and id = $2 and revoked_at is null",
            )
            .bind(scope.org_id())
            .bind(family_id)
            .execute(&mut *tx)
            .await?;
            if let Some(user_id) = revoked {
                let session = RevokedSession {
                    id: session_id,
                    user_id,
                };
                events::sessions_revoked(&mut tx, scope, &[session]).await?;
            }
            RotateOutcome::ReuseDetected { family_id }
        }
        None => return Err(StoreError::Malformed("status")),
    };
    tx.commit().await?;
    Ok(outcome)
}

pub async fn delete_rotated_before<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    before: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from refresh_token where org_id = $1 and status = 'rotated' and rotated_at < $2",
    )
    .bind(scope.org_id())
    .bind(before)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn revoke<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update refresh_family set revoked_at = coalesce(revoked_at, clock_timestamp()) \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .execute(db)
    .await?;
    one_affected(result)
}
