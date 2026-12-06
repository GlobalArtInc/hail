use std::fmt;

use hail_proto::profile::CredentialMode;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::sip_accounts::{mode_str, parse_mode};
use super::{OrgScope, StoreError, column, one_affected, parsed};

macro_rules! account_columns {
    () => {
        "c.id, c.sip_server_id, s.label as server_label, s.domain as server_domain, c.aor, \
         c.auth_user, c.display_name, c.call_display, c.credential_mode, \
         c.secret_ref is not null as has_secret, c.password_changed_at, c.revision, \
         c.created_at, c.updated_at, lower(coalesce(c.display_name, c.aor)) as sort_key"
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdminAccountRow {
    pub id: Uuid,
    pub sip_server_id: Uuid,
    pub server_label: Option<String>,
    pub server_domain: String,
    pub aor: String,
    pub auth_user: Option<String>,
    pub display_name: Option<String>,
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    pub has_secret: bool,
    pub password_changed_at: Option<OffsetDateTime>,
    pub revision: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub sort_key: String,
}

impl AdminAccountRow {
    fn from_row(row: &PgRow) -> Result<AdminAccountRow, StoreError> {
        Ok(AdminAccountRow {
            id: column(row, "id")?,
            sip_server_id: column(row, "sip_server_id")?,
            server_label: column(row, "server_label")?,
            server_domain: column(row, "server_domain")?,
            aor: column(row, "aor")?,
            auth_user: column(row, "auth_user")?,
            display_name: column(row, "display_name")?,
            call_display: column(row, "call_display")?,
            credential_mode: parsed(row, "credential_mode", parse_mode)?,
            has_secret: column(row, "has_secret")?,
            password_changed_at: column(row, "password_changed_at")?,
            revision: column(row, "revision")?,
            created_at: column(row, "created_at")?,
            updated_at: column(row, "updated_at")?,
            sort_key: column(row, "sort_key")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccountFilter {
    pub pattern: Option<String>,
    pub sip_server_id: Option<Uuid>,
    pub unassigned: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct LockedAccount {
    pub id: Uuid,
    pub sip_server_id: Uuid,
    pub revision: i64,
    pub secret_ref: Option<String>,
}

impl fmt::Debug for LockedAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LockedAccount")
            .field("id", &self.id)
            .field("sip_server_id", &self.sip_server_id)
            .field("revision", &self.revision)
            .field("has_secret", &self.secret_ref.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountChange {
    pub sip_server_id: Uuid,
    pub aor: String,
    pub auth_user: String,
    pub display_name: String,
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
}

pub async fn page<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &AccountFilter,
    after: Option<(&str, Uuid)>,
    limit: u32,
) -> Result<Vec<AdminAccountRow>, StoreError> {
    let (key, id) = after.map_or((None, None), |(key, id)| (Some(key), Some(id)));
    let rows = sqlx::query(concat!(
        "select ",
        account_columns!(),
        " from sip_account c join sip_server s on s.org_id = c.org_id and s.id = c.sip_server_id",
        " where c.org_id = $1 and ($2::text is null or ",
        "lower(coalesce(c.display_name, '')) like $2 or lower(c.aor) like $2 ",
        "or lower(coalesce(c.auth_user, '')) like $2) ",
        "and ($3::uuid is null or c.sip_server_id = $3) ",
        "and (not $4 or not exists (select 1 from assignment a ",
        "where a.org_id = c.org_id and a.account_id = c.id)) ",
        "and ($5::text is null or (lower(coalesce(c.display_name, c.aor)), c.id) > ($5, $6)) ",
        "order by lower(coalesce(c.display_name, c.aor)), c.id limit $7"
    ))
    .bind(scope.org_id())
    .bind(&filter.pattern)
    .bind(filter.sip_server_id)
    .bind(filter.unassigned)
    .bind(key)
    .bind(id)
    .bind(i64::from(limit))
    .fetch_all(db)
    .await?;
    rows.iter().map(AdminAccountRow::from_row).collect()
}

pub async fn count<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    filter: &AccountFilter,
) -> Result<i64, StoreError> {
    let total = sqlx::query_scalar(
        "select count(*) from sip_account c where c.org_id = $1 and ($2::text is null or \
         lower(coalesce(c.display_name, '')) like $2 or lower(c.aor) like $2 \
         or lower(coalesce(c.auth_user, '')) like $2) \
         and ($3::uuid is null or c.sip_server_id = $3) \
         and (not $4 or not exists (select 1 from assignment a \
         where a.org_id = c.org_id and a.account_id = c.id))",
    )
    .bind(scope.org_id())
    .bind(&filter.pattern)
    .bind(filter.sip_server_id)
    .bind(filter.unassigned)
    .fetch_one(db)
    .await?;
    Ok(total)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<AdminAccountRow>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        account_columns!(),
        " from sip_account c join sip_server s on s.org_id = c.org_id and s.id = c.sip_server_id",
        " where c.org_id = $1 and c.id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(AdminAccountRow::from_row).transpose()
}

pub async fn revision<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<i64>, StoreError> {
    let revision =
        sqlx::query_scalar("select revision from sip_account where org_id = $1 and id = $2")
            .bind(scope.org_id())
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(revision)
}

pub async fn lock<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<LockedAccount>, StoreError> {
    let row = sqlx::query(
        "select id, sip_server_id, revision, secret_ref from sip_account \
         where org_id = $1 and id = $2 for update",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref()
        .map(|row| {
            Ok(LockedAccount {
                id: column(row, "id")?,
                sip_server_id: column(row, "sip_server_id")?,
                revision: column(row, "revision")?,
                secret_ref: column(row, "secret_ref")?,
            })
        })
        .transpose()
}

pub async fn insert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    account: &AccountChange,
    secret_ref: &str,
) -> Result<Uuid, StoreError> {
    let id = sqlx::query_scalar(
        "insert into sip_account (id, org_id, sip_server_id, aor, auth_user, display_name, \
         call_display, credential_mode, secret_ref, password_changed_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, now()) returning id",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(account.sip_server_id)
    .bind(&account.aor)
    .bind(&account.auth_user)
    .bind(&account.display_name)
    .bind(&account.call_display)
    .bind(mode_str(account.credential_mode))
    .bind(secret_ref)
    .fetch_one(db)
    .await?;
    Ok(id)
}

pub async fn change<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    account: &AccountChange,
    new_secret_ref: Option<&str>,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update sip_account set sip_server_id = $3, aor = $4, auth_user = $5, display_name = $6, \
         call_display = $7, credential_mode = $8, secret_ref = coalesce($9, secret_ref), \
         password_changed_at = case when $9::text is null then password_changed_at else now() end, \
         revision = revision + 1, updated_at = now() where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(account.sip_server_id)
    .bind(&account.aor)
    .bind(&account.auth_user)
    .bind(&account.display_name)
    .bind(&account.call_display)
    .bind(mode_str(account.credential_mode))
    .bind(new_secret_ref)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn bump<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result =
        sqlx::query("update sip_account set revision = revision + 1 where org_id = $1 and id = $2")
            .bind(scope.org_id())
            .bind(id)
            .execute(db)
            .await?;
    one_affected(result)
}

pub async fn delete<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query("delete from sip_account where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(db)
        .await?;
    one_affected(result)
}
