use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, one_affected};

#[derive(Debug, Clone, PartialEq)]
pub struct IdentityLink {
    pub id: Uuid,
    pub user_id: Uuid,
    pub method_id: String,
    pub subject: String,
    pub created_at: OffsetDateTime,
}

impl IdentityLink {
    fn from_row(row: &PgRow) -> Result<IdentityLink, StoreError> {
        Ok(IdentityLink {
            id: column(row, "id")?,
            user_id: column(row, "user_id")?,
            method_id: column(row, "method_id")?,
            subject: column(row, "subject")?,
            created_at: column(row, "created_at")?,
        })
    }
}

pub async fn create<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    method_id: &str,
    subject: &str,
) -> Result<IdentityLink, StoreError> {
    let row = sqlx::query(
        "insert into identity_link (id, org_id, user_id, method_id, subject) \
         values ($1, $2, $3, $4, $5) returning id, user_id, method_id, subject, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(scope.org_id())
    .bind(user_id)
    .bind(method_id)
    .bind(subject)
    .fetch_one(db)
    .await?;
    IdentityLink::from_row(&row)
}

pub async fn find<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    method_id: &str,
    subject: &str,
) -> Result<Option<IdentityLink>, StoreError> {
    let row = sqlx::query(
        "select id, user_id, method_id, subject, created_at from identity_link \
         where org_id = $1 and method_id = $2 and subject = $3",
    )
    .bind(scope.org_id())
    .bind(method_id)
    .bind(subject)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(IdentityLink::from_row).transpose()
}

pub async fn list_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<IdentityLink>, StoreError> {
    let rows = sqlx::query(
        "select id, user_id, method_id, subject, created_at from identity_link \
         where org_id = $1 and user_id = $2 order by method_id, subject",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(IdentityLink::from_row).collect()
}

pub async fn delete<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    id: Uuid,
) -> Result<(), StoreError> {
    let result = sqlx::query("delete from identity_link where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(id)
        .execute(db)
        .await?;
    one_affected(result)
}
