use sqlx::PgExecutor;
use uuid::Uuid;

use super::{OrgScope, StoreError, one_affected};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminRole {
    Admin,
}

impl AdminRole {
    pub fn as_str(self) -> &'static str {
        match self {
            AdminRole::Admin => "admin",
        }
    }

    pub(super) fn parse(text: &str) -> Option<AdminRole> {
        match text {
            "admin" => Some(AdminRole::Admin),
            _ => None,
        }
    }

    pub(super) fn parse_all(texts: &[String]) -> Result<Vec<AdminRole>, StoreError> {
        texts
            .iter()
            .map(|text| AdminRole::parse(text).ok_or(StoreError::Malformed("roles")))
            .collect()
    }
}

pub async fn grant<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    role: AdminRole,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into admin_role (org_id, user_id, role) values ($1, $2, $3) on conflict do nothing",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(role.as_str())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn revoke<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    role: AdminRole,
) -> Result<(), StoreError> {
    let result =
        sqlx::query("delete from admin_role where org_id = $1 and user_id = $2 and role = $3")
            .bind(scope.org_id())
            .bind(user_id)
            .bind(role.as_str())
            .execute(db)
            .await?;
    one_affected(result)
}

pub async fn roles_of<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<AdminRole>, StoreError> {
    let roles: Vec<String> = sqlx::query_scalar(
        "select role from admin_role where org_id = $1 and user_id = $2 order by role",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    roles
        .iter()
        .map(|role| AdminRole::parse(role).ok_or(StoreError::Malformed("role")))
        .collect()
}

pub async fn holders<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    role: AdminRole,
) -> Result<Vec<Uuid>, StoreError> {
    Ok(sqlx::query_scalar(
        "select user_id from admin_role where org_id = $1 and role = $2 order by user_id",
    )
    .bind(scope.org_id())
    .bind(role.as_str())
    .fetch_all(db)
    .await?)
}
