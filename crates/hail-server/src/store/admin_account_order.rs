use sqlx::PgConnection;
use uuid::Uuid;

use super::{OrgScope, StoreError, one_affected};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderedUser {
    pub version: i64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderedAssignment {
    pub id: Uuid,
    pub account_id: Uuid,
    pub position: i32,
}

pub async fn lock_user(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<OrderedUser>, StoreError> {
    let row: Option<(i64, String)> = sqlx::query_as(
        "select version, coalesce(display_name, email) from app_user \
         where org_id = $1 and id = $2 for no key update",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(|(version, name)| OrderedUser { version, name }))
}

pub async fn lock_accounts(
    connection: &mut PgConnection,
    scope: &OrgScope,
    ids: &[Uuid],
) -> Result<Vec<Uuid>, StoreError> {
    Ok(sqlx::query_scalar(
        "select id from sip_account where org_id = $1 and id = any($2) order by id for update",
    )
    .bind(scope.org_id())
    .bind(ids)
    .fetch_all(&mut *connection)
    .await?)
}

pub async fn lock_assignments(
    connection: &mut PgConnection,
    scope: &OrgScope,
    ids: &[Uuid],
) -> Result<Vec<OrderedAssignment>, StoreError> {
    let rows: Vec<(Uuid, Uuid, i32)> = sqlx::query_as(
        "select id, account_id, position from assignment \
         where org_id = $1 and id = any($2) order by id for update",
    )
    .bind(scope.org_id())
    .bind(ids)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, account_id, position)| OrderedAssignment {
            id,
            account_id,
            position,
        })
        .collect())
}

pub async fn bump_user(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query("update app_user set version = version where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(&mut *connection)
        .await?;
    one_affected(result)
}
