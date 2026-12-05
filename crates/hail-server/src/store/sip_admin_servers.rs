use hail_proto::profile::{CredentialMode, SipServer};
use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use super::sip_accounts::{mode_str, parse_mode};
use super::sip_servers::{SipServerRow, settings_of};
use super::{OrgScope, StoreError, column, one_affected, parsed};

macro_rules! server_columns {
    () => {
        "s.id, s.label, s.domain, s.port, s.settings, s.created_at, s.updated_at, \
         s.default_credential_mode, s.revision, lower(coalesce(s.label, s.domain)) as sort_key"
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdminServerRow {
    pub row: SipServerRow,
    pub default_credential_mode: CredentialMode,
    pub revision: i64,
    pub account_count: i64,
    pub sort_key: String,
}

impl AdminServerRow {
    fn from_row(row: &PgRow) -> Result<AdminServerRow, StoreError> {
        Ok(AdminServerRow {
            row: SipServerRow::from_row(row)?,
            default_credential_mode: parsed(row, "default_credential_mode", parse_mode)?,
            revision: column(row, "revision")?,
            account_count: column(row, "account_count")?,
            sort_key: column(row, "sort_key")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedServer {
    pub id: Uuid,
    pub domain: String,
    pub revision: i64,
}

pub async fn page<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    after: Option<(&str, Uuid)>,
    limit: u32,
) -> Result<Vec<AdminServerRow>, StoreError> {
    let (key, id) = after.map_or((None, None), |(key, id)| (Some(key), Some(id)));
    let rows = sqlx::query(concat!(
        "select ",
        server_columns!(),
        ", (select count(*) from sip_account c where c.org_id = s.org_id ",
        "and c.sip_server_id = s.id) as account_count from sip_server s where s.org_id = $1 and ($2::text is null or ",
        "(lower(coalesce(s.label, s.domain)), s.id) > ($2, $3)) ",
        "order by lower(coalesce(s.label, s.domain)), s.id limit $4"
    ))
    .bind(scope.org_id())
    .bind(key)
    .bind(id)
    .bind(i64::from(limit))
    .fetch_all(db)
    .await?;
    rows.iter().map(AdminServerRow::from_row).collect()
}

pub async fn count<'c>(db: impl PgExecutor<'c>, scope: &OrgScope) -> Result<i64, StoreError> {
    let total = sqlx::query_scalar("select count(*) from sip_server where org_id = $1")
        .bind(scope.org_id())
        .fetch_one(db)
        .await?;
    Ok(total)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<AdminServerRow>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        server_columns!(),
        ", (select count(*) from sip_account c where c.org_id = s.org_id ",
        "and c.sip_server_id = s.id) as account_count from sip_server s where s.org_id = $1 and s.id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(AdminServerRow::from_row).transpose()
}

pub async fn lock<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    exclusive: bool,
) -> Result<Option<LockedServer>, StoreError> {
    let row = if exclusive {
        sqlx::query(
            "select id, domain, revision from sip_server where org_id = $1 and id = $2 for update",
        )
    } else {
        sqlx::query(
            "select id, domain, revision from sip_server where org_id = $1 and id = $2 for share",
        )
    }
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref()
        .map(|row| {
            Ok(LockedServer {
                id: column(row, "id")?,
                domain: column(row, "domain")?,
                revision: column(row, "revision")?,
            })
        })
        .transpose()
}

fn settings(server: &SipServer) -> Result<Value, StoreError> {
    settings_of(server).map(Value::Object)
}

pub async fn insert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    server: &SipServer,
    mode: CredentialMode,
) -> Result<Uuid, StoreError> {
    let id = sqlx::query_scalar(
        "insert into sip_server (id, org_id, label, domain, port, settings, default_credential_mode) \
         values ($1, $2, $3, $4, $5, $6, $7) returning id",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(&server.label)
    .bind(&server.domain)
    .bind(server.port.map(i32::from))
    .bind(settings(server)?)
    .bind(mode_str(mode))
    .fetch_one(db)
    .await?;
    Ok(id)
}

pub async fn replace<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    server: &SipServer,
    mode: CredentialMode,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update sip_server set label = $3, domain = $4, port = $5, settings = $6, \
         default_credential_mode = $7, revision = revision + 1, updated_at = now() \
         where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(&server.label)
    .bind(&server.domain)
    .bind(server.port.map(i32::from))
    .bind(settings(server)?)
    .bind(mode_str(mode))
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn readdress_accounts<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    domain: &str,
) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "update sip_account set aor = regexp_replace(aor, '@[^@]*$', '@' || $3), \
         revision = revision + 1, updated_at = now() \
         where org_id = $1 and sip_server_id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(domain)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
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
