use sqlx::{Acquire, PgExecutor, Postgres};
use time::OffsetDateTime;

use super::refresh_families::TokenHash;
use super::{OrgScope, StoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureWindow {
    pub stale_before: OffsetDateTime,
    pub threshold: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reservation {
    Admitted {
        count: i32,
        locked_until: Option<OffsetDateTime>,
    },
    Locked,
}

pub async fn reserve<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    key: &TokenHash,
    now: OffsetDateTime,
    window: FailureWindow,
    lock_until: impl FnOnce(i32) -> OffsetDateTime,
) -> Result<Reservation, StoreError> {
    let mut tx = db.begin().await?;
    let count: Option<i32> = sqlx::query_scalar(
        "insert into signin_failure as f (org_id, username_hash, window_start, count) \
         values ($1, $2, $3, 1) \
         on conflict (org_id, username_hash) do update set \
         window_start = case when f.window_start <= $4 \
           and (f.locked_until is null or f.locked_until <= $4) then $3 else f.window_start end, \
         count = case when f.window_start <= $4 \
           and (f.locked_until is null or f.locked_until <= $4) then 1 else f.count + 1 end, \
         locked_until = case when f.window_start <= $4 \
           and (f.locked_until is null or f.locked_until <= $4) then null else f.locked_until end \
         where f.locked_until is null or f.locked_until <= $3 \
         returning count",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .bind(now)
    .bind(window.stale_before)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(count) = count else {
        tx.rollback().await?;
        return Ok(Reservation::Locked);
    };
    let locked_until = if count >= window.threshold {
        let until = lock_until(count);
        sqlx::query(
            "update signin_failure set locked_until = $3 where org_id = $1 and username_hash = $2",
        )
        .bind(scope.org_id())
        .bind(key.as_slice())
        .bind(until)
        .execute(&mut *tx)
        .await?;
        Some(until)
    } else {
        None
    };
    tx.commit().await?;
    Ok(Reservation::Admitted {
        count,
        locked_until,
    })
}

pub async fn clear<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &TokenHash,
) -> Result<bool, StoreError> {
    let result = sqlx::query("delete from signin_failure where org_id = $1 and username_hash = $2")
        .bind(scope.org_id())
        .bind(key.as_slice())
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn locked_until<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &TokenHash,
) -> Result<Option<OffsetDateTime>, StoreError> {
    let until: Option<Option<OffsetDateTime>> = sqlx::query_scalar(
        "select locked_until from signin_failure where org_id = $1 and username_hash = $2",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .fetch_optional(db)
    .await?;
    Ok(until.flatten())
}

pub async fn delete_stale<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    stale_before: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from signin_failure where org_id = $1 and window_start <= $2 \
         and (locked_until is null or locked_until <= $2)",
    )
    .bind(scope.org_id())
    .bind(stale_before)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
