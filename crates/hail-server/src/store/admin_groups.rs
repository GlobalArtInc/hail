use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use super::admin_devices::Person;
use super::admin_users::NameCursor;
use super::groups::GroupSource;
use super::{OrgScope, StoreError, column, parsed};

macro_rules! group_summary {
    () => {
        "select g.id, g.name, g.source, g.version, lower(g.name) as sort_key, \
         (select count(*) from group_member m where m.org_id = g.org_id and m.group_id = g.id) \
         as member_count, \
         (select count(distinct a.account_id) from assignment a where a.org_id = g.org_id \
         and a.group_id = g.id) as line_count, \
         (select coalesce(sum((select count(*) from jsonb_object_keys(p.settings))), 0)::bigint \
         from policy p where p.org_id = g.org_id and p.group_id = g.id) as override_count \
         from app_group g "
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSummary {
    pub id: Uuid,
    pub name: String,
    pub source: GroupSource,
    pub version: i64,
    pub member_count: i64,
    pub line_count: i64,
    pub override_count: i64,
    pub sort_key: String,
}

impl GroupSummary {
    fn from_row(row: &PgRow) -> Result<GroupSummary, StoreError> {
        Ok(GroupSummary {
            id: column(row, "id")?,
            name: column(row, "name")?,
            source: parsed(row, "source", GroupSource::parse)?,
            version: column(row, "version")?,
            member_count: column(row, "member_count")?,
            line_count: column(row, "line_count")?,
            override_count: column(row, "override_count")?,
            sort_key: column(row, "sort_key")?,
        })
    }
}

pub async fn list<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    q: Option<&str>,
    after: Option<&NameCursor>,
    limit: i64,
) -> Result<Vec<GroupSummary>, StoreError> {
    let rows = sqlx::query(concat!(
        group_summary!(),
        "where g.org_id = $1 and ($2::text is null or strpos(lower(g.name), lower($2)) > 0) ",
        "and ($3::text is null or (lower(g.name), g.id) > ($3, $4)) ",
        "order by lower(g.name), g.id limit $5"
    ))
    .bind(scope.org_id())
    .bind(q)
    .bind(after.map(|cursor| cursor.key.as_str()))
    .bind(after.map(|cursor| cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await?;
    rows.iter().map(GroupSummary::from_row).collect()
}

pub async fn count<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    q: Option<&str>,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar(
        "select count(*) from app_group g where g.org_id = $1 \
         and ($2::text is null or strpos(lower(g.name), lower($2)) > 0)",
    )
    .bind(scope.org_id())
    .bind(q)
    .fetch_one(db)
    .await?)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<GroupSummary>, StoreError> {
    let row = sqlx::query(concat!(
        group_summary!(),
        "where g.org_id = $1 and g.id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(GroupSummary::from_row).transpose()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: Uuid,
    pub label: Option<String>,
    pub aor: String,
}

pub async fn lines<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    group_id: Uuid,
) -> Result<Vec<Line>, StoreError> {
    let rows: Vec<(Uuid, Option<String>, String)> = sqlx::query_as(
        "select s.id, s.display_name, s.aor from sip_account s where s.org_id = $1 \
         and exists (select 1 from assignment a where a.org_id = s.org_id \
         and a.account_id = s.id and a.group_id = $2) order by s.aor, s.id",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, label, aor)| Line { id, label, aor })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedGroup {
    pub name: String,
    pub source: GroupSource,
    pub version: i64,
}

pub async fn lock(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<LockedGroup>, StoreError> {
    let row: Option<(String, String, i64)> = sqlx::query_as(
        "select name, source, version from app_group where org_id = $1 and id = $2 for update",
    )
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    row.map(|(name, source, version)| {
        GroupSource::parse(&source)
            .map(|source| LockedGroup {
                name,
                source,
                version,
            })
            .ok_or(StoreError::Malformed("source"))
    })
    .transpose()
}

pub async fn lock_assignments(
    connection: &mut PgConnection,
    scope: &OrgScope,
    group_id: Uuid,
) -> Result<(), StoreError> {
    sqlx::query(
        "select id from assignment where org_id = $1 and group_id = $2 order by id for update",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub person: Person,
    pub sort_key: String,
}

pub async fn members<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    group_id: Uuid,
    q: Option<&str>,
    after: Option<&NameCursor>,
    limit: i64,
) -> Result<Vec<Member>, StoreError> {
    let rows: Vec<(Uuid, String, Option<String>, String)> = sqlx::query_as(
        "select u.id, u.email, u.display_name, lower(coalesce(u.display_name, u.email)) \
         from app_user u join group_member m \
         on m.org_id = u.org_id and m.user_id = u.id \
         where u.org_id = $1 and m.group_id = $2 \
         and ($3::text is null or strpos(lower(coalesce(u.display_name, '')), lower($3)) > 0 \
         or strpos(lower(u.email), lower($3)) > 0) \
         and ($4::text is null or (lower(coalesce(u.display_name, u.email)), u.id) > ($4, $5)) \
         order by lower(coalesce(u.display_name, u.email)), u.id limit $6",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .bind(q)
    .bind(after.map(|cursor| cursor.key.as_str()))
    .bind(after.map(|cursor| cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, email, display_name, sort_key)| Member {
            person: Person {
                id,
                email,
                display_name,
            },
            sort_key,
        })
        .collect())
}

pub async fn count_members<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    group_id: Uuid,
    q: Option<&str>,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar(
        "select count(*) from app_user u join group_member m \
         on m.org_id = u.org_id and m.user_id = u.id \
         where u.org_id = $1 and m.group_id = $2 \
         and ($3::text is null or strpos(lower(coalesce(u.display_name, '')), lower($3)) > 0 \
         or strpos(lower(u.email), lower($3)) > 0)",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .bind(q)
    .fetch_one(db)
    .await?)
}

pub async fn add_member(
    connection: &mut PgConnection,
    scope: &OrgScope,
    group_id: Uuid,
    user_id: Uuid,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "insert into group_member (org_id, group_id, user_id) values ($1, $2, $3) \
         on conflict do nothing",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .bind(user_id)
    .execute(&mut *connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn remove_member(
    connection: &mut PgConnection,
    scope: &OrgScope,
    group_id: Uuid,
    user_id: Uuid,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "delete from group_member where org_id = $1 and group_id = $2 and user_id = $3",
    )
    .bind(scope.org_id())
    .bind(group_id)
    .bind(user_id)
    .execute(&mut *connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn user_exists<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<bool, StoreError> {
    Ok(
        sqlx::query_scalar("select exists (select 1 from app_user where org_id = $1 and id = $2)")
            .bind(scope.org_id())
            .bind(user_id)
            .fetch_one(db)
            .await?,
    )
}
