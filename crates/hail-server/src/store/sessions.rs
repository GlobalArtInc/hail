use sqlx::postgres::PgRow;
use sqlx::{Acquire, PgConnection, PgExecutor, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

use super::devices::DeviceStatus;
use super::events::{self, RevokedSession};
use super::users::UserStatus;
use super::{OrgScope, StoreError, column, found, one_affected};

macro_rules! columns {
    () => {
        "id, user_id, device_id, client_id, created_at, expires_at, revoked_at"
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: Uuid,
    pub user_id: Uuid,
    pub device_id: Option<Uuid>,
    pub client_id: String,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
}

impl Session {
    pub fn is_live(&self, now: OffsetDateTime) -> bool {
        self.revoked_at.is_none() && now < self.expires_at
    }

    pub(super) fn from_row(row: &PgRow) -> Result<Session, StoreError> {
        Ok(Session {
            id: column(row, "id")?,
            user_id: column(row, "user_id")?,
            device_id: column(row, "device_id")?,
            client_id: column(row, "client_id")?,
            created_at: column(row, "created_at")?,
            expires_at: column(row, "expires_at")?,
            revoked_at: column(row, "revoked_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewSession {
    pub user_id: Uuid,
    pub device_id: Option<Uuid>,
    pub client_id: String,
    pub expires_at: OffsetDateTime,
}

pub async fn create<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    session: &NewSession,
) -> Result<Session, StoreError> {
    insert(db, scope, session, None).await
}

pub async fn create_at<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    session: &NewSession,
    created_at: OffsetDateTime,
) -> Result<Session, StoreError> {
    insert(db, scope, session, Some(created_at)).await
}

async fn insert<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    session: &NewSession,
    created_at: Option<OffsetDateTime>,
) -> Result<Session, StoreError> {
    let mut tx = db.begin().await?;
    let mut replaced = Vec::new();
    let user_status: Option<String> =
        sqlx::query_scalar("select status from app_user where org_id = $1 and id = $2 for share")
            .bind(scope.org_id())
            .bind(session.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    if UserStatus::parse(&found(user_status)?) != Some(UserStatus::Active) {
        return Err(StoreError::Inactive);
    }
    if let Some(device_id) = session.device_id {
        let device_status: Option<String> = sqlx::query_scalar(
            "select status from device where org_id = $1 and id = $2 and user_id = $3 for update",
        )
        .bind(scope.org_id())
        .bind(device_id)
        .bind(session.user_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(status) = device_status {
            if DeviceStatus::parse(&status) != Some(DeviceStatus::Active) {
                return Err(StoreError::Inactive);
            }
            replaced = revoke_device_sessions(&mut tx, scope, device_id).await?;
        }
    }
    let row = sqlx::query(concat!(
        "insert into session (id, org_id, user_id, device_id, client_id, expires_at, created_at) ",
        "values ($1, $2, $3, $4, $5, $6, coalesce($7, now())) returning ",
        columns!()
    ))
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(session.user_id)
    .bind(session.device_id)
    .bind(&session.client_id)
    .bind(session.expires_at)
    .bind(created_at)
    .fetch_one(&mut *tx)
    .await?;
    let session = Session::from_row(&row)?;
    events::sessions_revoked(&mut tx, scope, &replaced).await?;
    tx.commit().await?;
    Ok(session)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<Session>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from session where org_id = $1 and id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(Session::from_row).transpose()
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionAuthorization {
    pub session: Session,
    pub user_active: bool,
    pub device_active: Option<bool>,
    pub lifetime_ends_at: Option<OffsetDateTime>,
}

pub async fn authorization<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<SessionAuthorization>, StoreError> {
    let row = sqlx::query(
        "select s.id, s.user_id, s.device_id, s.client_id, s.created_at, s.expires_at, \
         s.revoked_at, s.lifetime_ends_at, u.status as user_status, d.status as device_status \
         from session s \
         join app_user u on u.org_id = s.org_id and u.id = s.user_id \
         left join device d on d.org_id = s.org_id and d.id = s.device_id \
         where s.org_id = $1 and s.id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let user_status: String = column(&row, "user_status")?;
    let device_status: Option<String> = column(&row, "device_status")?;
    Ok(Some(SessionAuthorization {
        session: Session::from_row(&row)?,
        user_active: UserStatus::parse(&user_status) == Some(UserStatus::Active),
        device_active: device_status
            .map(|status| DeviceStatus::parse(&status) == Some(DeviceStatus::Active)),
        lifetime_ends_at: column(&row, "lifetime_ends_at")?,
    }))
}

pub async fn extend<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    until: OffsetDateTime,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update session set expires_at = greatest(expires_at, $3) \
         where org_id = $1 and id = $2 and revoked_at is null",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(until)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn live_for_device<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    device_id: Uuid,
) -> Result<Vec<Uuid>, StoreError> {
    let ids = sqlx::query_scalar(
        "select id from session where org_id = $1 and device_id = $2 and revoked_at is null \
         order by created_at, id",
    )
    .bind(scope.org_id())
    .bind(device_id)
    .fetch_all(db)
    .await?;
    Ok(ids)
}

pub async fn list_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<Session>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        columns!(),
        " from session where org_id = $1 and user_id = $2 order by created_at desc, id"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(Session::from_row).collect()
}

pub async fn revoke<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let mut tx = db.begin().await?;
    let revoked: Option<Uuid> = sqlx::query_scalar(
        "update session set revoked_at = clock_timestamp() \
         where org_id = $1 and id = $2 and revoked_at is null returning user_id",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if revoked.is_none() {
        let exists: Option<Uuid> =
            sqlx::query_scalar("select id from session where org_id = $1 and id = $2")
                .bind(scope.org_id())
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        found(exists)?;
    }
    sqlx::query(
        "update refresh_family set revoked_at = clock_timestamp() \
         where org_id = $1 and session_id = $2 and revoked_at is null",
    )
    .bind(scope.org_id())
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if let Some(user_id) = revoked {
        events::sessions_revoked(&mut tx, scope, &[RevokedSession { id, user_id }]).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn revoke_for_device<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    device_id: Uuid,
) -> Result<u64, StoreError> {
    let mut tx = db.begin().await?;
    let revoked = revoke_device_sessions(&mut tx, scope, device_id).await?;
    events::sessions_revoked(&mut tx, scope, &revoked).await?;
    tx.commit().await?;
    Ok(count(&revoked))
}

pub async fn revoke_for_user<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<u64, StoreError> {
    revoke_for_user_except(db, scope, user_id, None).await
}

pub async fn revoke_for_user_except<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    user_id: Uuid,
    keep: Option<Uuid>,
) -> Result<u64, StoreError> {
    let mut tx = db.begin().await?;
    let revoked = revoke_user_sessions(&mut tx, scope, user_id, keep).await?;
    events::sessions_revoked(&mut tx, scope, &revoked).await?;
    tx.commit().await?;
    Ok(count(&revoked))
}

pub(super) fn count(revoked: &[RevokedSession]) -> u64 {
    u64::try_from(revoked.len()).unwrap_or(u64::MAX)
}

pub(super) async fn revoke_device_sessions(
    connection: &mut PgConnection,
    scope: &OrgScope,
    device_id: Uuid,
) -> Result<Vec<RevokedSession>, StoreError> {
    let revoked: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "update session set revoked_at = clock_timestamp() \
         where org_id = $1 and device_id = $2 and revoked_at is null returning id, user_id",
    )
    .bind(scope.org_id())
    .bind(device_id)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query(
        "update refresh_family f set revoked_at = clock_timestamp() from session s \
         where f.org_id = $1 and s.org_id = $1 and s.id = f.session_id \
         and s.device_id = $2 and f.revoked_at is null",
    )
    .bind(scope.org_id())
    .bind(device_id)
    .execute(&mut *connection)
    .await?;
    Ok(revoked
        .into_iter()
        .map(|(id, user_id)| RevokedSession { id, user_id })
        .collect())
}

pub(super) async fn revoke_user_sessions(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
    keep: Option<Uuid>,
) -> Result<Vec<RevokedSession>, StoreError> {
    let revoked: Vec<Uuid> = sqlx::query_scalar(
        "update session set revoked_at = clock_timestamp() \
         where org_id = $1 and user_id = $2 and revoked_at is null and id is distinct from $3 \
         returning id",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(keep)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query(
        "update refresh_family f set revoked_at = clock_timestamp() from session s \
         where f.org_id = $1 and s.org_id = $1 and s.id = f.session_id \
         and s.user_id = $2 and s.id is distinct from $3 and f.revoked_at is null",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(keep)
    .execute(&mut *connection)
    .await?;
    Ok(revoked
        .into_iter()
        .map(|id| RevokedSession { id, user_id })
        .collect())
}

pub async fn end_lifetime_at<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    ends_at: OffsetDateTime,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update session set lifetime_ends_at = $3, expires_at = least(expires_at, $3) \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(ends_at)
    .execute(db)
    .await?;
    one_affected(result)
}
