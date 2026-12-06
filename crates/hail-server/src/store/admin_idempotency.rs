use serde_json::Value;
use sqlx::PgExecutor;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, one_affected};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotencyKey {
    pub session_id: Uuid,
    pub key: Uuid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredResponse {
    pub fingerprint: Vec<u8>,
    pub status: Option<i32>,
    pub body: Option<Value>,
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &IdempotencyKey,
) -> Result<Option<StoredResponse>, StoreError> {
    let row = sqlx::query(
        "select fingerprint, status, response from admin_idempotency \
         where org_id = $1 and session_id = $2 and key = $3 and expires_at > now()",
    )
    .bind(scope.org_id())
    .bind(key.session_id)
    .bind(key.key)
    .fetch_optional(db)
    .await?;
    row.as_ref()
        .map(|row| {
            Ok(StoredResponse {
                fingerprint: column(row, "fingerprint")?,
                status: column(row, "status")?,
                body: column(row, "response")?,
            })
        })
        .transpose()
}

pub async fn claim<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &IdempotencyKey,
    fingerprint: &[u8],
    lifetime_secs: i64,
) -> Result<bool, StoreError> {
    let claimed: Option<bool> = sqlx::query_scalar(
        "insert into admin_idempotency (org_id, session_id, key, fingerprint, expires_at) \
         values ($1, $2, $3, $4, now() + make_interval(secs => $5)) \
         on conflict (org_id, session_id, key) do update set fingerprint = excluded.fingerprint, \
         status = null, response = null, created_at = now(), expires_at = excluded.expires_at \
         where admin_idempotency.expires_at <= now() returning true",
    )
    .bind(scope.org_id())
    .bind(key.session_id)
    .bind(key.key)
    .bind(fingerprint)
    .bind(lifetime_secs as f64)
    .fetch_optional(db)
    .await?;
    Ok(claimed.unwrap_or(false))
}

pub async fn record<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    key: &IdempotencyKey,
    status: u16,
    body: &Value,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update admin_idempotency set status = $4, response = $5 \
         where org_id = $1 and session_id = $2 and key = $3",
    )
    .bind(scope.org_id())
    .bind(key.session_id)
    .bind(key.key)
    .bind(i32::from(status))
    .bind(body)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn purge_expired<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    batch: i64,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "delete from admin_idempotency where org_id = $1 and (session_id, key) in \
         (select session_id, key from admin_idempotency where org_id = $1 and expires_at <= now() \
         order by expires_at limit $2 for update skip locked)",
    )
    .bind(scope.org_id())
    .bind(batch)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
