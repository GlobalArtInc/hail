use sqlx::PgExecutor;
use uuid::Uuid;

use super::admin_roles::AdminRole;
use super::refresh_families::TokenHash;
use super::sessions::Session;
use super::users::UserStatus;
use super::{OrgScope, StoreError, column, one_affected};

#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleAuthorization {
    pub session: Session,
    pub user_active: bool,
    pub email: String,
    pub display_name: Option<String>,
    pub roles: Vec<AdminRole>,
}

pub async fn attach_secret<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    session_id: Uuid,
    hash: &TokenHash,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update session set console_secret_hash = $3 \
         where org_id = $1 and id = $2 and client_id = 'hail-console' and device_id is null \
         and console_secret_hash is null",
    )
    .bind(scope.org_id())
    .bind(session_id)
    .bind(hash.as_slice())
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn authorization<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    hash: &TokenHash,
) -> Result<Option<ConsoleAuthorization>, StoreError> {
    let row = sqlx::query(
        "select s.id, s.user_id, s.device_id, s.client_id, s.created_at, s.expires_at, \
         s.revoked_at, u.status as user_status, u.email, u.display_name, \
         array(select r.role from admin_role r where r.org_id = s.org_id and r.user_id = s.user_id \
         order by r.role) as roles from session s \
         join app_user u on u.org_id = s.org_id and u.id = s.user_id \
         where s.org_id = $1 and s.console_secret_hash = $2",
    )
    .bind(scope.org_id())
    .bind(hash.as_slice())
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let user_status: String = column(&row, "user_status")?;
    let roles: Vec<String> = column(&row, "roles")?;
    let roles = roles
        .iter()
        .map(|role| AdminRole::parse(role).ok_or(StoreError::Malformed("roles")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(ConsoleAuthorization {
        session: Session::from_row(&row)?,
        user_active: UserStatus::parse(&user_status) == Some(UserStatus::Active),
        email: column(&row, "email")?,
        display_name: column(&row, "display_name")?,
        roles,
    }))
}
