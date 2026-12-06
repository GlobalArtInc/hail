use serde_json::Value;
use sqlx::{PgConnection, PgExecutor};
use time::OffsetDateTime;
use uuid::Uuid;

use super::refresh_families::TokenHash;
use super::{OrgScope, StoreError, one_affected};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestKey<'a> {
    pub session_id: Uuid,
    pub route: &'a str,
    pub key: Uuid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredResponse {
    pub fingerprint: TokenHash,
    pub status: u16,
    pub body: Value,
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    request: RequestKey<'_>,
    since: OffsetDateTime,
) -> Result<Option<StoredResponse>, StoreError> {
    let row: Option<(Vec<u8>, Option<i16>, Option<Value>)> = sqlx::query_as(
        "select fingerprint, status, response from idempotency_record \
         where org_id = $1 and session_id = $2 and route = $3 and key = $4 and created_at > $5",
    )
    .bind(scope.org_id())
    .bind(request.session_id)
    .bind(request.route)
    .bind(request.key)
    .bind(since)
    .fetch_optional(db)
    .await?;
    let Some((fingerprint, status, body)) = row else {
        return Ok(None);
    };
    let fingerprint: TokenHash = fingerprint
        .try_into()
        .map_err(|_| StoreError::Malformed("fingerprint"))?;
    let (Some(status), Some(body)) = (status, body) else {
        return Err(StoreError::Malformed("response"));
    };
    let status = u16::try_from(status).map_err(|_| StoreError::Malformed("status"))?;
    Ok(Some(StoredResponse {
        fingerprint,
        status,
        body,
    }))
}

pub async fn claim(
    connection: &mut PgConnection,
    scope: &OrgScope,
    request: RequestKey<'_>,
    fingerprint: &TokenHash,
    now: OffsetDateTime,
    since: OffsetDateTime,
) -> Result<bool, StoreError> {
    sqlx::query(
        "delete from idempotency_record where org_id = $1 and session_id = $2 and route = $3 \
         and key = $4 and created_at <= $5",
    )
    .bind(scope.org_id())
    .bind(request.session_id)
    .bind(request.route)
    .bind(request.key)
    .bind(since)
    .execute(&mut *connection)
    .await?;
    let claimed: Option<Uuid> = sqlx::query_scalar(
        "insert into idempotency_record (org_id, session_id, route, key, fingerprint, created_at) \
         values ($1, $2, $3, $4, $5, $6) on conflict do nothing returning key",
    )
    .bind(scope.org_id())
    .bind(request.session_id)
    .bind(request.route)
    .bind(request.key)
    .bind(fingerprint.as_slice())
    .bind(now)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(claimed.is_some())
}

pub async fn complete(
    connection: &mut PgConnection,
    scope: &OrgScope,
    request: RequestKey<'_>,
    status: u16,
    body: &Value,
) -> Result<(), StoreError> {
    let status = i16::try_from(status).map_err(|_| StoreError::Malformed("status"))?;
    let result = sqlx::query(
        "update idempotency_record set status = $5, response = $6 \
         where org_id = $1 and session_id = $2 and route = $3 and key = $4",
    )
    .bind(scope.org_id())
    .bind(request.session_id)
    .bind(request.route)
    .bind(request.key)
    .bind(status)
    .bind(body)
    .execute(&mut *connection)
    .await?;
    one_affected(result)
}

pub async fn purge_before<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    before: OffsetDateTime,
) -> Result<u64, StoreError> {
    let result =
        sqlx::query("delete from idempotency_record where org_id = $1 and created_at <= $2")
            .bind(scope.org_id())
            .bind(before)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}
