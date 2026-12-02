use sqlx::{Acquire, PgExecutor, Postgres};
use time::OffsetDateTime;

use super::refresh_families::TokenHash;
use super::{OrgScope, StoreError};

pub struct Counter<'a> {
    pub key: &'a TokenHash,
    pub threshold: i32,
    pub lock_until: &'a (dyn Fn(i32) -> OffsetDateTime + Sync),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    pub counter: usize,
    pub failures: i32,
    pub locked_until: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reservation {
    Admitted { triggered: Vec<Trigger> },
    Locked,
}

pub async fn reserve<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    now: OffsetDateTime,
    stale_before: OffsetDateTime,
    counters: &[Counter<'_>],
) -> Result<Reservation, StoreError> {
    let mut tx = db.begin().await?;
    let mut triggered = Vec::new();
    for (index, counter) in counters.iter().enumerate() {
        let count: Option<i32> = sqlx::query_scalar(
            "insert into signin_failure as f (org_id, username_hash, window_start, \
             last_failure_at, count) values ($1, $2, $3, $3, 1) \
             on conflict (org_id, username_hash) do update set \
             window_start = case when f.last_failure_at <= $4 \
               and (f.locked_until is null or f.locked_until <= $4) then $3 else f.window_start end, \
             count = case when f.last_failure_at <= $4 \
               and (f.locked_until is null or f.locked_until <= $4) then 1 else f.count + 1 end, \
             locked_until = case when f.last_failure_at <= $4 \
               and (f.locked_until is null or f.locked_until <= $4) then null else f.locked_until end, \
             last_failure_at = $3 \
             where f.locked_until is null or f.locked_until <= $3 \
             returning count",
        )
        .bind(scope.org_id())
        .bind(counter.key.as_slice())
        .bind(now)
        .bind(stale_before)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(count) = count else {
            tx.rollback().await?;
            return Ok(Reservation::Locked);
        };
        if count >= counter.threshold {
            let until = (counter.lock_until)(count);
            sqlx::query(
                "update signin_failure set locked_until = $3 \
                 where org_id = $1 and username_hash = $2",
            )
            .bind(scope.org_id())
            .bind(counter.key.as_slice())
            .bind(until)
            .execute(&mut *tx)
            .await?;
            triggered.push(Trigger {
                counter: index,
                failures: count,
                locked_until: until,
            });
        }
    }
    tx.commit().await?;
    Ok(Reservation::Admitted { triggered })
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

pub async fn release<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    key: &TokenHash,
    threshold: i32,
) -> Result<(), StoreError> {
    let mut tx = db.begin().await?;
    sqlx::query(
        "delete from signin_failure where org_id = $1 and username_hash = $2 and count <= 1",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "update signin_failure set count = count - 1, \
         locked_until = case when count - 1 < $3 then null else locked_until end \
         where org_id = $1 and username_hash = $2 and count > 1",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .bind(threshold)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureState {
    pub count: i32,
    pub locked_until: Option<OffsetDateTime>,
}

pub async fn state<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &TokenHash,
) -> Result<Option<FailureState>, StoreError> {
    let row: Option<(i32, Option<OffsetDateTime>)> = sqlx::query_as(
        "select count, locked_until from signin_failure \
         where org_id = $1 and username_hash = $2",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(count, locked_until)| FailureState {
        count,
        locked_until,
    }))
}

pub async fn delete_stale<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    stale_before: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from signin_failure where org_id = $1 and username_hash in \
         (select username_hash from signin_failure where org_id = $1 \
         and last_failure_at <= $2 and (locked_until is null or locked_until <= $2) \
         for update skip locked)",
    )
    .bind(scope.org_id())
    .bind(stale_before)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
