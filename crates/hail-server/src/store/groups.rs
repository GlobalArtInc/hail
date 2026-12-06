use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, found, one_affected, parsed};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupSource {
    Local,
    Claim,
    Ldap,
}

impl GroupSource {
    pub fn as_str(self) -> &'static str {
        match self {
            GroupSource::Local => "local",
            GroupSource::Claim => "claim",
            GroupSource::Ldap => "ldap",
        }
    }

    pub(super) fn parse(text: &str) -> Option<GroupSource> {
        match text {
            "local" => Some(GroupSource::Local),
            "claim" => Some(GroupSource::Claim),
            "ldap" => Some(GroupSource::Ldap),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub id: Uuid,
    pub name: String,
    pub source: GroupSource,
    pub created_at: OffsetDateTime,
}

impl Group {
    fn from_row(row: &PgRow) -> Result<Group, StoreError> {
        Ok(Group {
            id: column(row, "id")?,
            name: column(row, "name")?,
            source: parsed(row, "source", GroupSource::parse)?,
            created_at: column(row, "created_at")?,
        })
    }
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    name: &str,
    source: GroupSource,
) -> Result<Group, StoreError> {
    let row = sqlx::query(
        "insert into app_group (id, org_id, name, source) values ($1, $2, $3, $4) \
         returning id, name, source, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(name)
    .bind(source.as_str())
    .fetch_one(db)
    .await?;
    Group::from_row(&row)
}

pub async fn find_by_id<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<Group>, StoreError> {
    let row = sqlx::query(
        "select id, name, source, created_at from app_group where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(Group::from_row).transpose()
}

pub async fn list<'c>(db: impl PgExecutor<'c>, scope: &OrgScope) -> Result<Vec<Group>, StoreError> {
    let rows = sqlx::query(
        "select id, name, source, created_at from app_group where org_id = $1 order by name, id",
    )
    .bind(scope.org_id())
    .fetch_all(db)
    .await?;
    rows.iter().map(Group::from_row).collect()
}

pub async fn rename<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    name: &str,
) -> Result<Group, StoreError> {
    let row = sqlx::query(
        "update app_group set name = $3 where org_id = $1 and id = $2 \
         returning id, name, source, created_at",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(name)
    .fetch_optional(db)
    .await?;
    Group::from_row(&found(row)?)
}

pub async fn delete<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query("delete from app_group where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(db)
        .await?;
    one_affected(result)
}

pub async fn add_member<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    group_id: Uuid,
    user_id: Uuid,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into group_member (org_id, group_id, user_id) values ($1, $2, $3) \
         on conflict do nothing",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn remove_member<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    group_id: Uuid,
    user_id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "delete from group_member where org_id = $1 and group_id = $2 and user_id = $3",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .bind(user_id)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn members<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    group_id: Uuid,
) -> Result<Vec<Uuid>, StoreError> {
    Ok(sqlx::query_scalar(
        "select user_id from group_member where org_id = $1 and group_id = $2 order by user_id",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .fetch_all(db)
    .await?)
}

pub async fn groups_of_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<Group>, StoreError> {
    let rows = sqlx::query(
        "select g.id, g.name, g.source, g.created_at from app_group g \
         join group_member m on m.org_id = g.org_id and m.group_id = g.id \
         where g.org_id = $1 and m.user_id = $2 order by g.name, g.id",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(Group::from_row).collect()
}
