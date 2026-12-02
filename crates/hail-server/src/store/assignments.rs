use std::fmt;

use hail_proto::profile::CredentialMode;
use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::sip_accounts::{SipAccount, columns, parse_mode};
use super::{OrgScope, StoreError, column, one_affected, parsed};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentTarget {
    User(Uuid),
    Group(Uuid),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub id: Uuid,
    pub account_id: Uuid,
    pub target: AssignmentTarget,
    pub position: i32,
    pub created_at: OffsetDateTime,
}

impl Assignment {
    fn from_row(row: &PgRow) -> Result<Assignment, StoreError> {
        let user_id: Option<Uuid> = column(row, "user_id")?;
        let group_id: Option<Uuid> = column(row, "group_id")?;
        let target = match (user_id, group_id) {
            (Some(user_id), None) => AssignmentTarget::User(user_id),
            (None, Some(group_id)) => AssignmentTarget::Group(group_id),
            _ => return Err(StoreError::Malformed("assignment target")),
        };
        Ok(Assignment {
            id: column(row, "id")?,
            account_id: column(row, "account_id")?,
            target,
            position: column(row, "position")?,
            created_at: column(row, "created_at")?,
        })
    }
}

pub async fn assign<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    account_id: Uuid,
    target: AssignmentTarget,
    position: i32,
) -> Result<Assignment, StoreError> {
    let (user_id, group_id) = match target {
        AssignmentTarget::User(user_id) => (Some(user_id), None),
        AssignmentTarget::Group(group_id) => (None, Some(group_id)),
    };
    let row = sqlx::query(
        "insert into assignment (id, org_id, account_id, user_id, group_id, position) \
         values ($1, $2, $3, $4, $5, $6) \
         returning id, account_id, user_id, group_id, position, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(account_id)
    .bind(user_id)
    .bind(group_id)
    .bind(position)
    .fetch_one(db)
    .await?;
    Assignment::from_row(&row)
}

pub async fn unassign<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query("delete from assignment where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(db)
        .await?;
    one_affected(result)
}

pub async fn list_for_account<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    account_id: Uuid,
) -> Result<Vec<Assignment>, StoreError> {
    let rows = sqlx::query(
        "select id, account_id, user_id, group_id, position, created_at from assignment \
         where org_id = $1 and account_id = $2 order by position, id",
    )
    .bind(scope.org_id())
    .bind(account_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(Assignment::from_row).collect()
}

pub async fn accounts_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<SipAccount>, StoreError> {
    let rows = sqlx::query(concat!(
        "with ranked as (select account_id, min(position) as rank from assignment ",
        "where org_id = $1 and (user_id = $2 or group_id in ",
        "(select group_id from group_member where org_id = $1 and user_id = $2)) ",
        "group by account_id) select ",
        columns!(),
        " from sip_account join ranked on ranked.account_id = sip_account.id ",
        "where sip_account.org_id = $1 order by ranked.rank, sip_account.id"
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(SipAccount::from_row).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileServerRow {
    pub id: Uuid,
    pub domain: String,
    pub label: Option<String>,
    pub port: Option<i32>,
    pub settings: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileAccountRow {
    pub id: Uuid,
    pub aor: String,
    pub auth_user: Option<String>,
    pub display_name: Option<String>,
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    pub unique_user_per_registration: bool,
    pub server: ProfileServerRow,
}

impl ProfileAccountRow {
    fn from_row(row: &PgRow) -> Result<ProfileAccountRow, StoreError> {
        Ok(ProfileAccountRow {
            id: column(row, "id")?,
            aor: column(row, "aor")?,
            auth_user: column(row, "auth_user")?,
            display_name: column(row, "display_name")?,
            call_display: column(row, "call_display")?,
            credential_mode: parsed(row, "credential_mode", parse_mode)?,
            unique_user_per_registration: column(row, "unique_user_per_registration")?,
            server: ProfileServerRow {
                id: column(row, "server_id")?,
                domain: column(row, "server_domain")?,
                label: column(row, "server_label")?,
                port: column(row, "server_port")?,
                settings: column(row, "server_settings")?,
            },
        })
    }
}

#[derive(Clone, PartialEq)]
pub struct CredentialAccount {
    pub account: ProfileAccountRow,
    pub secret_ref: Option<String>,
    pub assigned: bool,
}

impl fmt::Debug for CredentialAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialAccount")
            .field("account", &self.account)
            .field("has_secret", &self.secret_ref.is_some())
            .field("assigned", &self.assigned)
            .finish()
    }
}

pub async fn credential_account<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    account_id: Uuid,
) -> Result<Option<CredentialAccount>, StoreError> {
    let row = sqlx::query(
        "select c.id, c.aor, c.auth_user, c.display_name, c.call_display, c.credential_mode, \
         c.unique_user_per_registration, c.secret_ref, s.id as server_id, \
         s.domain as server_domain, s.label as server_label, s.port as server_port, \
         s.settings as server_settings, exists (select 1 from assignment a \
         where a.org_id = $1 and a.account_id = c.id and (a.user_id = $2 or a.group_id in \
         (select m.group_id from group_member m where m.org_id = $1 and m.user_id = $2))) \
         as assigned from sip_account c \
         join sip_server s on s.org_id = c.org_id and s.id = c.sip_server_id \
         where c.org_id = $1 and c.id = $3",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(account_id)
    .fetch_optional(db)
    .await?;
    row.as_ref()
        .map(|row| {
            Ok(CredentialAccount {
                account: ProfileAccountRow::from_row(row)?,
                secret_ref: column(row, "secret_ref")?,
                assigned: column(row, "assigned")?,
            })
        })
        .transpose()
}

pub async fn profile_accounts_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<ProfileAccountRow>, StoreError> {
    let rows = sqlx::query(
        "with ranked as (select distinct on (a.account_id) a.account_id, a.position \
         from assignment a where a.org_id = $1 and (a.user_id = $2 or a.group_id in \
         (select m.group_id from group_member m where m.org_id = $1 and m.user_id = $2)) \
         order by a.account_id, (a.user_id is null), a.position, a.id) \
         select c.id, c.aor, c.auth_user, c.display_name, c.call_display, c.credential_mode, \
         c.unique_user_per_registration, s.id as server_id, s.domain as server_domain, \
         s.label as server_label, s.port as server_port, s.settings as server_settings \
         from ranked join sip_account c on c.id = ranked.account_id \
         join sip_server s on s.org_id = c.org_id and s.id = c.sip_server_id \
         where c.org_id = $1 order by ranked.position, c.id",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(ProfileAccountRow::from_row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_account_never_prints_its_secret_reference() {
        let reference = "0193c2a4-77aa-7c1e-9f00-5e1c90aa1234";
        let found = CredentialAccount {
            account: ProfileAccountRow {
                id: Uuid::now_v7(),
                aor: "sip:1001@pbx.example".to_owned(),
                auth_user: None,
                display_name: None,
                call_display: None,
                credential_mode: CredentialMode::Static,
                unique_user_per_registration: false,
                server: ProfileServerRow {
                    id: Uuid::now_v7(),
                    domain: "pbx.example".to_owned(),
                    label: None,
                    port: None,
                    settings: Value::Null,
                },
            },
            secret_ref: Some(reference.to_owned()),
            assigned: true,
        };
        let shown = format!("{found:?} {found:#?}");
        assert!(!shown.contains(reference));
        assert!(!shown.contains("5e1c90aa"));
        assert!(shown.contains("has_secret: true"));
        assert!(shown.contains("sip:1001@pbx.example"));
    }
}
