use std::fmt;

use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;

use super::{OrgScope, StoreError, column, found, one_affected};

pub const DEFAULT_METHOD_ID: &str = "local";
pub const DEFAULT_METHOD_KIND: &str = "password";
pub const DEFAULT_METHOD_LABEL: &str = "Hail account";

#[derive(Clone, PartialEq)]
pub struct MethodRow {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub enabled: bool,
    pub position: i32,
    pub config: Value,
}

impl fmt::Debug for MethodRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MethodRow")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("label", &self.label)
            .field("enabled", &self.enabled)
            .field("position", &self.position)
            .field("config", &"<redacted>")
            .finish()
    }
}

impl MethodRow {
    fn from_row(row: &PgRow) -> Result<MethodRow, StoreError> {
        Ok(MethodRow {
            id: column(row, "id")?,
            kind: column(row, "kind")?,
            label: column(row, "label")?,
            enabled: column(row, "enabled")?,
            position: column(row, "position")?,
            config: column(row, "config")?,
        })
    }
}

pub async fn list_enabled_ordered<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<MethodRow>, StoreError> {
    let rows = sqlx::query(
        "select id, kind, label, enabled, position, config from auth_method \
         where org_id = $1 and enabled order by position, id",
    )
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(MethodRow::from_row).collect()
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<MethodRow>, StoreError> {
    let rows = sqlx::query(
        "select id, kind, label, enabled, position, config from auth_method \
         where org_id = $1 order by position, id",
    )
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(MethodRow::from_row).collect()
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: &str,
) -> Result<Option<MethodRow>, StoreError> {
    let row = sqlx::query(
        "select id, kind, label, enabled, position, config from auth_method \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(MethodRow::from_row).transpose()
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    method: &MethodRow,
) -> Result<MethodRow, StoreError> {
    let row = sqlx::query(
        "insert into auth_method (org_id, id, kind, label, enabled, position, config) \
         values ($1, $2, $3, $4, $5, $6, $7) \
         returning id, kind, label, enabled, position, config",
    )
    .bind(scope.org_id())
    .bind(&method.id)
    .bind(&method.kind)
    .bind(&method.label)
    .bind(method.enabled)
    .bind(method.position)
    .bind(&method.config)
    .fetch_one(db)
    .await?;
    MethodRow::from_row(&row)
}

pub async fn ensure_default_password_method<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "insert into auth_method (org_id, id, kind, label, enabled, position, config) \
         values ($1, $2, $3, $4, true, 0, '{}') on conflict (org_id, id) do nothing",
    )
    .bind(scope.org_id())
    .bind(DEFAULT_METHOD_ID)
    .bind(DEFAULT_METHOD_KIND)
    .bind(DEFAULT_METHOD_LABEL)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn update<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    method: &MethodRow,
) -> Result<MethodRow, StoreError> {
    let row = sqlx::query(
        "update auth_method set kind = $3, label = $4, enabled = $5, position = $6, config = $7, \
         updated_at = now() where org_id = $1 and id = $2 \
         returning id, kind, label, enabled, position, config",
    )
    .bind(scope.org_id())
    .bind(&method.id)
    .bind(&method.kind)
    .bind(&method.label)
    .bind(method.enabled)
    .bind(method.position)
    .bind(&method.config)
    .fetch_optional(db)
    .await?;
    MethodRow::from_row(&found(row)?)
}

pub async fn delete<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: &str,
) -> Result<(), StoreError> {
    let result = sqlx::query("delete from auth_method where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(db)
        .await?;
    one_affected(result)
}
