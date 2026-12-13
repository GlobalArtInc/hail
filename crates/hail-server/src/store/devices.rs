use sqlx::postgres::PgRow;
use sqlx::{Acquire, PgExecutor, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

use super::scope::lock_push_handle;
use super::{OrgScope, StoreError, column, events, found, parsed, sessions};

macro_rules! columns {
    () => {
        "id, user_id, client_id, platform, app_version, core_version, model, os_version, status, \
         created_at, last_seen, revoked_at, push_handle, hpke_public_key, hpke_suite"
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStatus {
    Active,
    Revoked,
}

impl DeviceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceStatus::Active => "active",
            DeviceStatus::Revoked => "revoked",
        }
    }

    pub(super) fn parse(text: &str) -> Option<DeviceStatus> {
        match text {
            "active" => Some(DeviceStatus::Active),
            "revoked" => Some(DeviceStatus::Revoked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: Uuid,
    pub user_id: Uuid,
    pub client_id: String,
    pub platform: String,
    pub app_version: String,
    pub core_version: String,
    pub model: Option<String>,
    pub os_version: Option<String>,
    pub status: DeviceStatus,
    pub created_at: OffsetDateTime,
    pub last_seen: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub push: Option<DevicePush>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevicePush {
    pub handle: String,
    pub hpke_public_key: [u8; 32],
    pub hpke_suite: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceDetails {
    pub model: Option<String>,
    pub os_version: Option<String>,
    pub push: Option<DevicePush>,
}

fn push_from_row(row: &PgRow) -> Result<Option<DevicePush>, StoreError> {
    let handle: Option<String> = column(row, "push_handle")?;
    let key: Option<Vec<u8>> = column(row, "hpke_public_key")?;
    let suite: Option<String> = column(row, "hpke_suite")?;
    match (handle, key, suite) {
        (None, None, None) => Ok(None),
        (Some(handle), Some(key), Some(hpke_suite)) => Ok(Some(DevicePush {
            handle,
            hpke_public_key: key
                .try_into()
                .map_err(|_| StoreError::Malformed("hpke_public_key"))?,
            hpke_suite,
        })),
        _ => Err(StoreError::Malformed("push_handle")),
    }
}

impl Device {
    fn from_row(row: &PgRow) -> Result<Device, StoreError> {
        Ok(Device {
            id: column(row, "id")?,
            user_id: column(row, "user_id")?,
            client_id: column(row, "client_id")?,
            platform: column(row, "platform")?,
            app_version: column(row, "app_version")?,
            core_version: column(row, "core_version")?,
            model: column(row, "model")?,
            os_version: column(row, "os_version")?,
            status: parsed(row, "status", DeviceStatus::parse)?,
            created_at: column(row, "created_at")?,
            last_seen: column(row, "last_seen")?,
            revoked_at: column(row, "revoked_at")?,
            push: push_from_row(row)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewDevice {
    pub user_id: Uuid,
    pub client_id: String,
    pub platform: String,
    pub app_version: String,
    pub core_version: String,
    pub model: Option<String>,
    pub os_version: Option<String>,
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    device: &NewDevice,
) -> Result<Device, StoreError> {
    let row = sqlx::query(concat!(
        "insert into device (id, org_id, user_id, client_id, platform, app_version, core_version, ",
        "model, os_version) values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning ",
        columns!()
    ))
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(device.user_id)
    .bind(&device.client_id)
    .bind(&device.platform)
    .bind(&device.app_version)
    .bind(&device.core_version)
    .bind(&device.model)
    .bind(&device.os_version)
    .fetch_one(db)
    .await?;
    Device::from_row(&row)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<Device>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from device where org_id = $1 and id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(Device::from_row).transpose()
}

pub async fn active_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<Device>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        columns!(),
        " from device where org_id = $1 and user_id = $2 and status = 'active' ",
        "order by last_seen desc, id"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(Device::from_row).collect()
}

pub async fn touch<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    app_version: &str,
    core_version: &str,
) -> Result<Device, StoreError> {
    let row = sqlx::query(concat!(
        "update device set last_seen = now(), app_version = $3, core_version = $4 ",
        "where org_id = $1 and id = $2 and status = 'active' returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(app_version)
    .bind(core_version)
    .fetch_optional(db)
    .await?;
    Device::from_row(&found(row)?)
}

pub async fn update_details<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    id: Uuid,
    user_id: Uuid,
    details: &DeviceDetails,
) -> Result<Device, StoreError> {
    let push = details.push.as_ref();
    let mut tx = db.begin().await?;
    if let Some(push) = push {
        lock_push_handle(&mut *tx, &push.handle).await?;
        sqlx::query(
            "update device set push_handle = null, hpke_public_key = null, hpke_suite = null \
             where org_id = $1 and push_handle = $2 and id <> $3",
        )
        .bind(scope.org_id())
        .bind(&push.handle)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    let row = sqlx::query(concat!(
        "update device set model = $4, os_version = $5, push_handle = $6, hpke_public_key = $7, ",
        "hpke_suite = $8 where org_id = $1 and id = $2 and user_id = $3 and status = 'active' ",
        "returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(user_id)
    .bind(&details.model)
    .bind(&details.os_version)
    .bind(push.map(|push| push.handle.as_str()))
    .bind(push.map(|push| push.hpke_public_key.as_slice()))
    .bind(push.map(|push| push.hpke_suite.as_str()))
    .fetch_optional(&mut *tx)
    .await?;
    let device = Device::from_row(&found(row)?)?;
    tx.commit().await?;
    Ok(device)
}

pub async fn clear_push<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    handle: &str,
) -> Result<u64, StoreError> {
    let mut tx = db.begin().await?;
    lock_push_handle(&mut *tx, handle).await?;
    let cleared = sqlx::query(
        "update device set push_handle = null, hpke_public_key = null, hpke_suite = null \
         where org_id = $1 and push_handle = $2",
    )
    .bind(scope.org_id())
    .bind(handle)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(cleared.rows_affected())
}

pub async fn revoke<'c>(
    db: impl Acquire<'c, Database = Postgres>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Device, StoreError> {
    let mut tx = db.begin().await?;
    let row = sqlx::query(concat!(
        "update device set status = 'revoked', revoked_at = clock_timestamp() ",
        "where org_id = $1 and id = $2 and status = 'active' returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (device, newly_revoked) = match row {
        Some(row) => (Device::from_row(&row)?, true),
        None => (found(find(&mut *tx, scope, id).await?)?, false),
    };
    let sessions = sessions::revoke_device_sessions(&mut tx, scope, id).await?;
    if newly_revoked {
        events::device_revoked(&mut tx, scope, device.user_id, device.id).await?;
    }
    events::sessions_revoked(&mut tx, scope, &sessions).await?;
    tx.commit().await?;
    Ok(device)
}
