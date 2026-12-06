use sqlx::PgConnection;
use uuid::Uuid;

use super::events::{self, RevokedSession};
use super::users::UserStatus;
use super::{OrgScope, StoreError, one_affected};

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

pub async fn current_admins(
    connection: &mut PgConnection,
    scope: &OrgScope,
) -> Result<Vec<(Uuid, UserStatus)>, StoreError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select u.id, u.status from app_user u join admin_role r \
         on r.org_id = u.org_id and r.user_id = u.id \
         where u.org_id = $1 and r.role = 'admin' order by u.id",
    )
    .bind(scope.org_id())
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(id, status)| {
            UserStatus::parse(&status)
                .map(|status| (id, status))
                .ok_or(StoreError::Malformed("status"))
        })
        .collect()
}

pub async fn end_console_sessions(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<u64, StoreError> {
    let ended: Vec<Uuid> = sqlx::query_scalar(
        "update session set revoked_at = clock_timestamp() \
         where org_id = $1 and user_id = $2 and client_id = 'hail-console' \
         and device_id is null and revoked_at is null returning id",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query(
        "update refresh_family f set revoked_at = clock_timestamp() from session s \
         where f.org_id = $1 and s.org_id = $1 and s.id = f.session_id and s.user_id = $2 \
         and s.client_id = 'hail-console' and s.device_id is null and f.revoked_at is null",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .execute(&mut *connection)
    .await?;
    let revoked: Vec<RevokedSession> = ended
        .into_iter()
        .map(|id| RevokedSession { id, user_id })
        .collect();
    events::sessions_revoked(connection, scope, &revoked).await?;
    Ok(u64::try_from(revoked.len()).unwrap_or(u64::MAX))
}
