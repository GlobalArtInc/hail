use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use super::assignments::AssignmentTarget;
use super::{OrgScope, StoreError, column, found, one_affected};

macro_rules! view_columns {
    () => {
        "a.id, a.account_id, a.user_id, a.group_id, a.position, a.revision, \
         coalesce(u.display_name, u.email) as user_name, g.name as group_name, \
         (select count(*) from group_member m where m.org_id = a.org_id \
         and m.group_id = a.group_id) as member_count"
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssigneeView {
    User {
        id: Uuid,
        name: String,
    },
    Group {
        id: Uuid,
        name: String,
        members: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentView {
    pub id: Uuid,
    pub account_id: Uuid,
    pub assignee: AssigneeView,
    pub position: i32,
    pub revision: i64,
}

impl AssignmentView {
    fn from_row(row: &PgRow) -> Result<AssignmentView, StoreError> {
        let user_id: Option<Uuid> = column(row, "user_id")?;
        let group_id: Option<Uuid> = column(row, "group_id")?;
        let assignee = match (user_id, group_id) {
            (Some(id), None) => AssigneeView::User {
                id,
                name: column(row, "user_name")?,
            },
            (None, Some(id)) => AssigneeView::Group {
                id,
                name: column(row, "group_name")?,
                members: column(row, "member_count")?,
            },
            _ => return Err(StoreError::Malformed("assignment target")),
        };
        Ok(AssignmentView {
            id: column(row, "id")?,
            account_id: column(row, "account_id")?,
            assignee,
            position: column(row, "position")?,
            revision: column(row, "revision")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockedAssignment {
    pub id: Uuid,
    pub account_id: Uuid,
    pub position: i32,
    pub revision: i64,
}

pub async fn views_for_accounts<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    account_ids: &[Uuid],
) -> Result<Vec<AssignmentView>, StoreError> {
    let rows = sqlx::query(concat!(
        "select ",
        view_columns!(),
        " from assignment a left join app_user u on u.org_id = a.org_id and u.id = a.user_id ",
        "left join app_group g on g.org_id = a.org_id and g.id = a.group_id ",
        "where a.org_id = $1 and a.account_id = any($2) order by a.account_id, a.position, a.id"
    ))
    .bind(scope.org_id())
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    rows.iter().map(AssignmentView::from_row).collect()
}

pub async fn view<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<AssignmentView, StoreError> {
    let row = sqlx::query(concat!(
        "select ",
        view_columns!(),
        " from assignment a left join app_user u on u.org_id = a.org_id and u.id = a.user_id ",
        "left join app_group g on g.org_id = a.org_id and g.id = a.group_id ",
        "where a.org_id = $1 and a.id = $2"
    ))
    .bind(scope.org_id())
    .bind(id)
    .fetch_optional(db)
    .await?;
    AssignmentView::from_row(&found(row)?)
}

pub async fn account_of<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<Uuid>, StoreError> {
    let account =
        sqlx::query_scalar("select account_id from assignment where org_id = $1 and id = $2")
            .bind(scope.org_id())
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(account)
}

pub async fn lock<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    account_id: Uuid,
) -> Result<Option<LockedAssignment>, StoreError> {
    let row = sqlx::query(
        "select id, account_id, position, revision from assignment \
         where org_id = $1 and id = $2 and account_id = $3 for update",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(account_id)
    .fetch_optional(db)
    .await?;
    row.as_ref()
        .map(|row| {
            Ok(LockedAssignment {
                id: column(row, "id")?,
                account_id: column(row, "account_id")?,
                position: column(row, "position")?,
                revision: column(row, "revision")?,
            })
        })
        .transpose()
}

fn target_ids(target: AssignmentTarget) -> (Option<Uuid>, Option<Uuid>) {
    match target {
        AssignmentTarget::User(user_id) => (Some(user_id), None),
        AssignmentTarget::Group(group_id) => (None, Some(group_id)),
    }
}

pub async fn next_position<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    target: AssignmentTarget,
) -> Result<i64, StoreError> {
    let highest: i64 = match target {
        AssignmentTarget::User(user_id) => {
            sqlx::query_scalar(
                "select coalesce(max(position), 0)::bigint from assignment \
                 where org_id = $1 and user_id = $2",
            )
            .bind(scope.org_id())
            .bind(user_id)
            .fetch_one(db)
            .await?
        }
        AssignmentTarget::Group(group_id) => {
            sqlx::query_scalar(
                "select coalesce(max(position), 0)::bigint from assignment \
                 where org_id = $1 and group_id = $2",
            )
            .bind(scope.org_id())
            .bind(group_id)
            .fetch_one(db)
            .await?
        }
    };
    Ok(highest + 1)
}

pub async fn insert<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    account_id: Uuid,
    target: AssignmentTarget,
    position: i32,
) -> Result<Uuid, StoreError> {
    let (user_id, group_id) = target_ids(target);
    let id = sqlx::query_scalar(
        "insert into assignment (id, org_id, account_id, user_id, group_id, position) \
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(account_id)
    .bind(user_id)
    .bind(group_id)
    .bind(position)
    .fetch_one(db)
    .await?;
    Ok(id)
}

pub async fn set_position<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
    position: i32,
) -> Result<(), StoreError> {
    let result = sqlx::query(
        "update assignment set position = $3, revision = revision + 1 where org_id = $1 and id = $2",
    )
    .bind(scope.org_id())
    .bind(id)
    .bind(position)
    .execute(db)
    .await?;
    one_affected(result)
}

pub async fn delete<'c>(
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
