use sqlx::PgExecutor;
use time::OffsetDateTime;
use uuid::Uuid;

use super::refresh_families::TokenHash;
use super::{OrgScope, StoreError};

pub async fn is_known<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &TokenHash,
    since: OffsetDateTime,
) -> Result<bool, StoreError> {
    let known: Option<bool> = sqlx::query_scalar(
        "select last_success_at > $3 from known_network \
         where org_id = $1 and network_key = $2",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .bind(since)
    .fetch_optional(db)
    .await?;
    Ok(known.unwrap_or(false))
}

pub async fn record<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &TokenHash,
    user_id: Uuid,
    at: OffsetDateTime,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into known_network (org_id, network_key, user_id, last_success_at) \
         values ($1, $2, $3, $4) on conflict (org_id, network_key) do update set \
         user_id = excluded.user_id, last_success_at = excluded.last_success_at",
    )
    .bind(scope.org_id())
    .bind(key.as_slice())
    .bind(user_id)
    .bind(at)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn keep_latest<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    limit: i64,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from known_network where org_id = $1 and user_id = $2 and network_key in \
         (select network_key from known_network where org_id = $1 and user_id = $2 \
         order by last_success_at desc, network_key offset $3 for update skip locked)",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(limit)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn delete_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<u64, StoreError> {
    let result = sqlx::query("delete from known_network where org_id = $1 and user_id = $2")
        .bind(scope.org_id())
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected())
}

pub async fn delete_stale<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    stale_before: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from known_network where org_id = $1 and network_key in \
         (select network_key from known_network where org_id = $1 \
         and last_success_at <= $2 for update skip locked)",
    )
    .bind(scope.org_id())
    .bind(stale_before)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
