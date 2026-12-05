use hail_proto::profile::CredentialMode;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, found, one_affected, parsed};

macro_rules! columns {
    () => {
        "id, sip_server_id, aor, auth_user, display_name, call_display, credential_mode, \
         secret_ref, unique_user_per_registration, created_at, updated_at"
    };
}

pub(super) use columns;

pub(super) fn mode_str(mode: CredentialMode) -> &'static str {
    match mode {
        CredentialMode::Static => "static",
        CredentialMode::Edge => "edge",
        CredentialMode::Ephemeral => "ephemeral",
    }
}

pub(super) fn parse_mode(text: &str) -> Option<CredentialMode> {
    match text {
        "static" => Some(CredentialMode::Static),
        "edge" => Some(CredentialMode::Edge),
        "ephemeral" => Some(CredentialMode::Ephemeral),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SipAccount {
    pub id: Uuid,
    pub sip_server_id: Uuid,
    pub aor: String,
    pub auth_user: Option<String>,
    pub display_name: Option<String>,
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    pub secret_ref: Option<String>,
    pub unique_user_per_registration: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl SipAccount {
    pub(super) fn from_row(row: &PgRow) -> Result<SipAccount, StoreError> {
        Ok(SipAccount {
            id: column(row, "id")?,
            sip_server_id: column(row, "sip_server_id")?,
            aor: column(row, "aor")?,
            auth_user: column(row, "auth_user")?,
            display_name: column(row, "display_name")?,
            call_display: column(row, "call_display")?,
            credential_mode: parsed(row, "credential_mode", parse_mode)?,
            secret_ref: column(row, "secret_ref")?,
            unique_user_per_registration: column(row, "unique_user_per_registration")?,
            created_at: column(row, "created_at")?,
            updated_at: column(row, "updated_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SipAccountFields {
    pub sip_server_id: Uuid,
    pub aor: String,
    pub auth_user: Option<String>,
    pub display_name: Option<String>,
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    pub unique_user_per_registration: bool,
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    account: &SipAccountFields,
) -> Result<SipAccount, StoreError> {
    let row = sqlx::query(concat!(
        "insert into sip_account (id, org_id, sip_server_id, aor, auth_user, display_name, ",
        "call_display, credential_mode, unique_user_per_registration) ",
        "values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning ",
        columns!()
    ))
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(account.sip_server_id)
    .bind(&account.aor)
    .bind(&account.auth_user)
    .bind(&account.display_name)
    .bind(&account.call_display)
    .bind(mode_str(account.credential_mode))
    .bind(account.unique_user_per_registration)
    .fetch_one(db)
    .await?;
    SipAccount::from_row(&row)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<SipAccount>, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        columns!(),
        " from sip_account where org_id = $1 and id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(SipAccount::from_row).transpose()
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<SipAccount>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        columns!(),
        " from sip_account where org_id = $1 order by aor, id"
    ))
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(SipAccount::from_row).collect()
}

pub async fn update<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    account: &SipAccountFields,
) -> Result<SipAccount, StoreError> {
    let row = sqlx::query(concat!(
        "update sip_account set sip_server_id = $3, aor = $4, auth_user = $5, display_name = $6, ",
        "call_display = $7, credential_mode = $8, unique_user_per_registration = $9, ",
        "updated_at = now() where org_id = $1 and id = $2 returning ",
        columns!()
    ))
    .bind(scope.org_id())
    .bind(id)
    .bind(account.sip_server_id)
    .bind(&account.aor)
    .bind(&account.auth_user)
    .bind(&account.display_name)
    .bind(&account.call_display)
    .bind(mode_str(account.credential_mode))
    .bind(account.unique_user_per_registration)
    .fetch_optional(db)
    .await?;
    SipAccount::from_row(&found(row)?)
}

pub async fn set_secret_ref<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    secret_ref: Option<&str>,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update sip_account set secret_ref = $3, updated_at = now() where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(secret_ref)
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
