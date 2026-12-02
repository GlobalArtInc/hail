use sqlx::postgres::PgRow;
use sqlx::{Acquire, PgExecutor, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, found, parsed, sessions};

macro_rules! columns {
    () => {
        "id, user_id, client_id, platform, app_version, core_version, model, os_version, status, \
         created_at, last_seen, revoked_at"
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
    let device = match row {
        Some(row) => Device::from_row(&row)?,
        None => found(find(&mut *tx, scope, id).await?)?,
    };
    sessions::revoke_device_sessions(&mut tx, scope, id).await?;
    tx.commit().await?;
    Ok(device)
}
