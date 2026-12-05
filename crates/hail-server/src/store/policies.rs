use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, found, one_affected};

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
    pub version: i64,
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
            version: column(row, "version")?,
            created_at: column(row, "created_at")?,
            updated_at: column(row, "updated_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayeredPolicy {
    pub policy: Policy,
    pub group_name: Option<String>,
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
                 version = policy.version + 1, updated_at = now() \
                 returning id, scope, scope_id, settings, locked_keys, version, created_at, updated_at",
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
                 version = policy.version + 1, updated_at = now() \
                 returning id, scope, scope_id, settings, locked_keys, version, created_at, updated_at",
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
        (kind, None) => sqlx::query(
            "select id, scope, scope_id, settings, locked_keys, version, created_at, updated_at \
                 from policy where org_id = $1 and scope = $2 and scope_id is null",
        )
        .bind(scope.org_id())
        .bind(kind)
        .fetch_optional(db)
        .await?,
        (kind, Some(scope_id)) => sqlx::query(
            "select id, scope, scope_id, settings, locked_keys, version, created_at, updated_at \
                 from policy where org_id = $1 and scope = $2 and scope_id = $3",
        )
        .bind(scope.org_id())
        .bind(kind)
        .bind(scope_id)
        .fetch_optional(db)
        .await?,
    };
    row.as_ref().map(Policy::from_row).transpose()
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Vec<Policy>, StoreError> {
    let rows = sqlx::query(
        "select id, scope, scope_id, settings, locked_keys, version, created_at, updated_at from policy \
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

pub async fn layers_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<LayeredPolicy>, StoreError> {
    let rows = sqlx::query(
        "select p.id, p.scope, p.scope_id, p.settings, p.locked_keys, p.version, p.created_at, p.updated_at, \
         g.name as group_name from policy p \
         left join app_group g on g.org_id = p.org_id and g.id = p.group_id \
         where p.org_id = $1 and (p.scope = 'org' or (p.scope = 'user' and p.scope_id = $2) \
         or (p.scope = 'group' and p.scope_id in \
         (select m.group_id from group_member m where m.org_id = $1 and m.user_id = $2))) \
         order by p.scope, g.name, p.scope_id nulls first",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(LayeredPolicy {
                policy: Policy::from_row(row)?,
                group_name: column(row, "group_name")?,
            })
        })
        .collect()
}

pub async fn lock_for_write(
    connection: &mut PgConnection,
    scope: &OrgScope,
    target: PolicyScope,
) -> Result<Policy, StoreError> {
    match target.parts() {
        (kind, None) => {
            sqlx::query(
                "insert into policy (id, org_id, scope, version) values ($1, $2, $3, 0) \
                 on conflict (org_id) where scope = 'org' do nothing",
            )
            .bind(Uuid::now_v7())
            .bind(scope.org_id())
            .bind(kind)
            .execute(&mut *connection)
            .await?;
        }
        (kind, Some(scope_id)) => {
            sqlx::query(
                "insert into policy (id, org_id, scope, scope_id, version) values ($1, $2, $3, $4, 0) \
                 on conflict (org_id, scope, scope_id) where scope_id is not null do nothing",
            )
            .bind(Uuid::now_v7())
            .bind(scope.org_id())
            .bind(kind)
            .bind(scope_id)
            .execute(&mut *connection)
            .await?;
        }
    }
    let (kind, scope_id) = target.parts();
    let row = sqlx::query(
        "select id, scope, scope_id, settings, locked_keys, version, created_at, updated_at \
         from policy where org_id = $1 and scope = $2 and scope_id is not distinct from $3 \
         for update",
    )
    .bind(scope.org_id())
    .bind(kind)
    .bind(scope_id)
    .fetch_optional(&mut *connection)
    .await?;
    Policy::from_row(&found(row)?)
}

pub async fn replace(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
    settings: &Value,
    locked_keys: &[String],
) -> Result<Policy, StoreError> {
    let row = sqlx::query(
        "update policy set settings = $3, locked_keys = $4, version = version + 1, \
         updated_at = now() where org_id = $1 and id = $2 \
         returning id, scope, scope_id, settings, locked_keys, version, created_at, updated_at",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(settings)
    .bind(locked_keys)
    .fetch_optional(&mut *connection)
    .await?;
    Policy::from_row(&found(row)?)
}
