use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor};
use time::OffsetDateTime;
use uuid::Uuid;

use super::devices::DeviceStatus;
use super::{OrgScope, StoreError, column, events, parsed, sessions};

macro_rules! device_select {
    () => {
        "select d.id, d.platform, d.os_version, d.model, d.app_version, d.core_version, d.status, \
         d.last_seen, d.revoked_at, d.version, d.push_handle is not null as push_registered, \
         u.id as user_id, u.email as user_email, u.display_name as user_display_name, \
         r.id as revoker_id, r.email as revoker_email, r.display_name as revoker_display_name \
         from device d join app_user u on u.org_id = d.org_id and u.id = d.user_id \
         left join app_user r on r.org_id = d.org_id and r.id = d.revoked_by "
    };
}

macro_rules! filters {
    () => {
        "and ($2::text is null or strpos(lower(coalesce(u.display_name, '')), lower($2)) > 0 \
         or strpos(lower(u.email), lower($2)) > 0 \
         or strpos(lower(coalesce(d.model, '')), lower($2)) > 0) \
         and ($3::text is null or d.status = $3) \
         and ($4::text is null or d.platform = $4) \
         and ($5::uuid is null or d.user_id = $5) "
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdminDevice {
    pub id: Uuid,
    pub user: Person,
    pub platform: String,
    pub os_version: Option<String>,
    pub model: Option<String>,
    pub app_version: String,
    pub core_version: String,
    pub status: DeviceStatus,
    pub last_seen: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub revoked_by: Option<Person>,
    pub push_registered: bool,
    pub version: i64,
}

impl AdminDevice {
    fn from_row(row: &PgRow) -> Result<AdminDevice, StoreError> {
        let revoker: Option<Uuid> = column(row, "revoker_id")?;
        let revoked_by = match revoker {
            Some(id) => Some(Person {
                id,
                email: column(row, "revoker_email")?,
                display_name: column(row, "revoker_display_name")?,
            }),
            None => None,
        };
        Ok(AdminDevice {
            id: column(row, "id")?,
            user: Person {
                id: column(row, "user_id")?,
                email: column(row, "user_email")?,
                display_name: column(row, "user_display_name")?,
            },
            platform: column(row, "platform")?,
            os_version: column(row, "os_version")?,
            model: column(row, "model")?,
            app_version: column(row, "app_version")?,
            core_version: column(row, "core_version")?,
            status: parsed(row, "status", DeviceStatus::parse)?,
            last_seen: column(row, "last_seen")?,
            revoked_at: column(row, "revoked_at")?,
            revoked_by,
            push_registered: column(row, "push_registered")?,
            version: column(row, "version")?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceFilter {
    pub q: Option<String>,
    pub status: Option<DeviceStatus>,
    pub platform: Option<String>,
    pub user_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeenCursor {
    pub last_seen: OffsetDateTime,
    pub id: Uuid,
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &DeviceFilter,
    after: Option<SeenCursor>,
    limit: i64,
) -> Result<Vec<AdminDevice>, StoreError> {
    let rows = sqlx::query(concat!(
        device_select!(),
        "where d.org_id = $1 ",
        filters!(),
        "and ($6::timestamptz is null or (d.last_seen, d.id) < ($6, $7)) ",
        "order by d.last_seen desc, d.id desc limit $8"
    ))
    .bind(scope.org_id())
    .bind(filter.q.as_deref())
    .bind(filter.status.map(DeviceStatus::as_str))
    .bind(filter.platform.as_deref())
    .bind(filter.user_id)
    .bind(after.map(|cursor| cursor.last_seen))
    .bind(after.map(|cursor| cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await?;
    rows.iter().map(AdminDevice::from_row).collect()
}

pub async fn count<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &DeviceFilter,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar(concat!(
        "select count(*) from device d join app_user u on u.org_id = d.org_id and u.id = d.user_id ",
        "where d.org_id = $1 ",
        filters!()
    ))
    .bind(scope.org_id())
    .bind(filter.q.as_deref())
    .bind(filter.status.map(DeviceStatus::as_str))
    .bind(filter.platform.as_deref())
    .bind(filter.user_id)
    .fetch_one(db)
    .await?)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<AdminDevice>, StoreError> {
    let row = sqlx::query(concat!(
        device_select!(),
        "where d.org_id = $1 and d.id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(AdminDevice::from_row).transpose()
}

pub async fn of_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<AdminDevice>, StoreError> {
    let rows = sqlx::query(concat!(
        device_select!(),
        "where d.org_id = $1 and d.user_id = $2 order by d.last_seen desc, d.id desc"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(AdminDevice::from_row).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revocation {
    Revoked { sessions: u64 },
    AlreadyRevoked,
    Missing,
}

pub async fn revoke(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
    revoked_by: Uuid,
) -> Result<Revocation, StoreError> {
    let row: Option<(String, Uuid)> = sqlx::query_as(
        "select status, user_id from device where org_id = $1 and id = $2 for update",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((status, user_id)) = row else {
        return Ok(Revocation::Missing);
    };
    if DeviceStatus::parse(&status) != Some(DeviceStatus::Active) {
        let revoked = sessions::revoke_device_sessions(connection, scope, id).await?;
        events::sessions_revoked(connection, scope, &revoked).await?;
        return Ok(Revocation::AlreadyRevoked);
    }
    sqlx::query(
        "update device set status = 'revoked', revoked_at = clock_timestamp(), revoked_by = $3 \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(revoked_by)
    .execute(&mut *connection)
    .await?;
    let revoked = sessions::revoke_device_sessions(connection, scope, id).await?;
    events::device_revoked(connection, scope, user_id, id).await?;
    events::sessions_revoked(connection, scope, &revoked).await?;
    Ok(Revocation::Revoked {
        sessions: revoked.len() as u64,
    })
}
