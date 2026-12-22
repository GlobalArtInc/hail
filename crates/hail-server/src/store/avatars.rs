use std::collections::HashMap;
use std::fmt;

use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use super::{OrgScope, StoreError};

#[derive(Clone, PartialEq, Eq)]
pub struct StoredAvatar {
    pub version: String,
    pub image: Vec<u8>,
}

impl fmt::Debug for StoredAvatar {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredAvatar")
            .field("version", &self.version)
            .field("size", &self.image.len())
            .finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NewUpload<'a> {
    pub image: &'a [u8],
    pub version: &'a str,
    pub updated_by: Uuid,
}

impl fmt::Debug for NewUpload<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewUpload")
            .field("version", &self.version)
            .field("size", &self.image.len())
            .field("updated_by", &self.updated_by)
            .finish()
    }
}

pub async fn tokens<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_ids: &[Uuid],
) -> Result<HashMap<Uuid, String>, StoreError> {
    if user_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select user_id, version from user_avatar \
         where org_id = $1 and user_id = any($2) and source = 'upload' and image is not null",
    )
    .bind(scope.org_id())
    .bind(user_ids)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn token<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<String>, StoreError> {
    let mut found = tokens(db, scope, std::slice::from_ref(&user_id)).await?;
    Ok(found.remove(&user_id))
}

pub async fn version_for_active_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar(
        "select a.version from user_avatar a \
         join app_user u on u.org_id = a.org_id and u.id = a.user_id \
         where a.org_id = $1 and a.user_id = $2 and a.source = 'upload' \
         and a.image is not null and u.status = 'active'",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?)
}

pub async fn version_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar(
        "select version from user_avatar \
         where org_id = $1 and user_id = $2 and source = 'upload' and image is not null",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?)
}

pub async fn for_active_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<StoredAvatar>, StoreError> {
    let row: Option<(String, Vec<u8>)> = sqlx::query_as(
        "select a.version, a.image from user_avatar a \
         join app_user u on u.org_id = a.org_id and u.id = a.user_id \
         where a.org_id = $1 and a.user_id = $2 and a.source = 'upload' \
         and a.image is not null and u.status = 'active'",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(version, image)| StoredAvatar { version, image }))
}

pub async fn for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<StoredAvatar>, StoreError> {
    let row: Option<(String, Vec<u8>)> = sqlx::query_as(
        "select version, image from user_avatar \
         where org_id = $1 and user_id = $2 and source = 'upload' and image is not null",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(version, image)| StoredAvatar { version, image }))
}

pub async fn upload_version(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar(
        "select version from user_avatar \
         where org_id = $1 and user_id = $2 and source = 'upload'",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(&mut *connection)
    .await?)
}

pub async fn set_upload(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
    upload: &NewUpload<'_>,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into user_avatar (org_id, user_id, source, image, version, updated_by, checked_at) \
         values ($1, $2, 'upload', $3, $4, $5, clock_timestamp()) \
         on conflict (org_id, user_id, source) do update set image = excluded.image, \
         version = excluded.version, updated_by = excluded.updated_by, \
         checked_at = excluded.checked_at",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(upload.image)
    .bind(upload.version)
    .bind(upload.updated_by)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

pub async fn clear_upload(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "delete from user_avatar where org_id = $1 and user_id = $2 and source = 'upload'",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .execute(&mut *connection)
    .await?;
    Ok(result.rows_affected() > 0)
}
