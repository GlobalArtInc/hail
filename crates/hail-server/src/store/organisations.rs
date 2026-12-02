use sqlx::PgExecutor;
use sqlx::postgres::PgRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError, column, found};

#[derive(Debug, Clone, PartialEq)]
pub struct Organisation {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub domains: Vec<String>,
    pub created_at: OffsetDateTime,
}

impl Organisation {
    fn from_row(row: &PgRow) -> Result<Organisation, StoreError> {
        Ok(Organisation {
            id: column(row, "id")?,
            name: column(row, "name")?,
            slug: column(row, "slug")?,
            domains: column(row, "domains")?,
            created_at: column(row, "created_at")?,
        })
    }
}

pub async fn get<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
) -> Result<Organisation, StoreError> {
    let row =
        sqlx::query("select id, name, slug, domains, created_at from organisation where id = $1")
            .bind(scope.org_id())
            .fetch_optional(db)
            .await?;
    Organisation::from_row(&found(row)?)
}
