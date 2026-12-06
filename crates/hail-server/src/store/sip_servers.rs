use hail_proto::profile::SipServer;
use serde_json::{Map, Value};
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, found, one_affected};

const COLUMN_FIELDS: [&str; 4] = ["id", "domain", "label", "port"];
const SETTINGS: &str = "settings";

#[derive(Debug, Clone, PartialEq)]
pub struct SipServerRow {
    pub id: Uuid,
    pub server: SipServer,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl SipServerRow {
    pub(super) fn from_row(row: &PgRow) -> Result<SipServerRow, StoreError> {
        let id: Uuid = column(row, "id")?;
        let domain: String = column(row, "domain")?;
        let label: Option<String> = column(row, "label")?;
        let port: Option<i32> = column(row, "port")?;
        let Value::Object(mut fields) = column::<Value>(row, SETTINGS)? else {
            return Err(StoreError::Malformed(SETTINGS));
        };
        if COLUMN_FIELDS.iter().any(|name| fields.contains_key(*name)) {
            return Err(StoreError::Malformed(SETTINGS));
        }
        fields.insert("id".to_owned(), Value::String(id.to_string()));
        fields.insert("domain".to_owned(), Value::String(domain));
        if let Some(label) = label {
            fields.insert("label".to_owned(), Value::String(label));
        }
        if let Some(port) = port {
            fields.insert("port".to_owned(), Value::from(port));
        }
        let server = serde_json::from_value(Value::Object(fields))
            .map_err(|_| StoreError::Malformed(SETTINGS))?;
        Ok(SipServerRow {
            id,
            server,
            created_at: column(row, "created_at")?,
            updated_at: column(row, "updated_at")?,
        })
    }
}

pub(super) fn settings_of(server: &SipServer) -> Result<Map<String, Value>, StoreError> {
    let Ok(Value::Object(mut fields)) = serde_json::to_value(server) else {
        return Err(StoreError::Invalid {
            constraint: SETTINGS.to_owned(),
        });
    };
    for name in COLUMN_FIELDS {
        fields.remove(name);
    }
    Ok(fields)
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    server: &SipServer,
) -> Result<SipServerRow, StoreError> {
    let settings = Value::Object(settings_of(server)?);
    let row = sqlx::query(
        "insert into sip_server (id, org_id, label, domain, port, settings) \
         values ($1, $2, $3, $4, $5, $6) \
         returning id, label, domain, port, settings, created_at, updated_at",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(&server.label)
    .bind(&server.domain)
    .bind(server.port.map(i32::from))
    .bind(&settings)
    .fetch_one(db)
    .await?;
    SipServerRow::from_row(&row)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<SipServerRow>, StoreError> {
    let row = sqlx::query(
        "select id, label, domain, port, settings, created_at, updated_at from sip_server \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(SipServerRow::from_row).transpose()
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<SipServerRow>, StoreError> {
    let rows = sqlx::query(
        "select id, label, domain, port, settings, created_at, updated_at from sip_server \
         where org_id = $1 order by domain, id",
    )
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(SipServerRow::from_row).collect()
}

pub async fn update<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    server: &SipServer,
) -> Result<SipServerRow, StoreError> {
    let settings = Value::Object(settings_of(server)?);
    let row = sqlx::query(
        "update sip_server set label = $3, domain = $4, port = $5, settings = $6, updated_at = now() \
         where org_id = $1 and id = $2 \
         returning id, label, domain, port, settings, created_at, updated_at",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(&server.label)
    .bind(&server.domain)
    .bind(server.port.map(i32::from))
    .bind(&settings)
    .fetch_optional(db)
    .await?;
    SipServerRow::from_row(&found(row)?)
}

pub async fn delete<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query("delete from sip_server where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(db)
        .await?;
    one_affected(result)
}
