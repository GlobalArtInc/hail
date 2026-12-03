use sqlx::PgExecutor;

use super::{OrgScope, StoreError};

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Option<String>, StoreError> {
    let reference = sqlx::query_scalar("select secret_ref from signin_key where org_id = $1")
        .bind(scope.org_id())
        .fetch_optional(db)
        .await?;
    Ok(reference)
}

pub async fn insert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    secret_ref: &str,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "insert into signin_key (org_id, secret_ref) values ($1, $2) \
         on conflict (org_id) do nothing",
    )
    .bind(scope.org_id())
    .bind(secret_ref)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete<'c>(db: impl PgExecutor<'c>, scope: &OrgScope) -> Result<bool, StoreError> {
    let result = sqlx::query("delete from signin_key where org_id = $1")
        .bind(scope.org_id())
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
