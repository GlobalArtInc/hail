use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, one_affected};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyScope {
    Org,
    Group(Uuid),
    User(Uuid),
}

impl PolicyScope {
    fn parts(self) -> (&'static str, Option<Uuid>) {
        match self {
            PolicyScope::Org => ("org", None),
            PolicyScope::Group(id) => ("group", Some(id)),
            PolicyScope::User(id) => ("user", Some(id)),
        }
    }

    fn from_parts(scope: &str, scope_id: Option<Uuid>) -> Option<PolicyScope> {
        match (scope, scope_id) {
            ("org", None) => Some(PolicyScope::Org),
            ("group", Some(id)) => Some(PolicyScope::Group(id)),
            ("user", Some(id)) => Some(PolicyScope::User(id)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub id: Uuid,
    pub scope: PolicyScope,
    pub settings: Value,
    pub locked_keys: Vec<String>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl Policy {
    fn from_row(row: &PgRow) -> Result<Policy, StoreError> {
        let scope: String = column(row, "scope")?;
        let scope_id: Option<Uuid> = column(row, "scope_id")?;
        Ok(Policy {
            id: column(row, "id")?,
            scope: PolicyScope::from_parts(&scope, scope_id)
                .ok_or(StoreError::Malformed("scope"))?,
            settings: column(row, "settings")?,
            locked_keys: column(row, "locked_keys")?,
            created_at: column(row, "created_at")?,
            updated_at: column(row, "updated_at")?,
        })
    }
}

pub async fn upsert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    target: PolicyScope,
    settings: &Value,
    locked_keys: &[String],
) -> Result<Policy, StoreError> {
    let row = match target.parts() {
        (kind, None) => {
            sqlx::query(
                "insert into policy (id, org_id, scope, settings, locked_keys) \
                 values ($1, $2, $3, $4, $5) \
                 on conflict (org_id) where scope = 'org' \
                 do update set settings = excluded.settings, locked_keys = excluded.locked_keys, \
                 updated_at = now() \
                 returning id, scope, scope_id, settings, locked_keys, created_at, updated_at",
            )
            .bind(Uuid::now_v7())
            .bind(scope.org_id())
            .bind(kind)
            .bind(settings)
            .bind(locked_keys)
            .fetch_one(db)
            .await?
        }
        (kind, Some(scope_id)) => {
            sqlx::query(
                "insert into policy (id, org_id, scope, scope_id, settings, locked_keys) \
                 values ($1, $2, $3, $4, $5, $6) \
                 on conflict (org_id, scope, scope_id) where scope_id is not null \
                 do update set settings = excluded.settings, locked_keys = excluded.locked_keys, \
                 updated_at = now() \
                 returning id, scope, scope_id, settings, locked_keys, created_at, updated_at",
            )
            .bind(Uuid::now_v7())
            .bind(scope.org_id())
            .bind(kind)
            .bind(scope_id)
            .bind(settings)
            .bind(locked_keys)
            .fetch_one(db)
            .await?
        }
    };
    Policy::from_row(&row)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    target: PolicyScope,
) -> Result<Option<Policy>, StoreError> {
    let row = match target.parts() {
        (kind, None) => {
            sqlx::query(
                "select id, scope, scope_id, settings, locked_keys, created_at, updated_at \
                 from policy where org_id = $1 and scope = $2 and scope_id is null",
            )
            .bind(scope.org_id())
            .bind(kind)
            .fetch_optional(db)
            .await?
        }
        (kind, Some(scope_id)) => {
            sqlx::query(
                "select id, scope, scope_id, settings, locked_keys, created_at, updated_at \
                 from policy where org_id = $1 and scope = $2 and scope_id = $3",
            )
            .bind(scope.org_id())
            .bind(kind)
            .bind(scope_id)
            .fetch_optional(db)
            .await?
        }
    };
    row.as_ref().map(Policy::from_row).transpose()
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<Policy>, StoreError> {
    let rows = sqlx::query(
        "select id, scope, scope_id, settings, locked_keys, created_at, updated_at from policy \
         where org_id = $1 order by scope, scope_id nulls first",
    )
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(Policy::from_row).collect()
}

pub async fn delete<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    target: PolicyScope,
) -> Result<(), StoreError> {
    let result = match target.parts() {
        (kind, None) => {
            sqlx::query("delete from policy where org_id = $1 and scope = $2 and scope_id is null")
                .bind(scope.org_id())
                .bind(kind)
                .execute(db)
                .await?
        }
        (kind, Some(scope_id)) => {
            sqlx::query("delete from policy where org_id = $1 and scope = $2 and scope_id = $3")
                .bind(scope.org_id())
                .bind(kind)
                .bind(scope_id)
                .execute(db)
                .await?
        }
    };
    one_affected(result)
}
