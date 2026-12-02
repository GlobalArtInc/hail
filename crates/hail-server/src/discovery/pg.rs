use sqlx::PgPool;
use tokio::sync::OnceCell;

use crate::store::auth_methods;
use crate::store::{OrgScope, StoreError};

use super::source::{MethodRow, MethodRows, MethodSource, SourceError};

const ORGANISATION_MISSING: &str = "the organisation has not been created yet";

pub struct PgMethodSource {
    pool: PgPool,
    scope: OnceCell<OrgScope>,
}

impl PgMethodSource {
    pub fn new(pool: PgPool) -> PgMethodSource {
        PgMethodSource {
            pool,
            scope: OnceCell::new(),
        }
    }

    async fn scope(&self) -> Result<&OrgScope, StoreError> {
        self.scope
            .get_or_try_init(|| OrgScope::single(&self.pool))
            .await
    }

    async fn rows(&self) -> Result<Vec<MethodRow>, StoreError> {
        let scope = self.scope().await?;
        auth_methods::list_enabled_ordered(&self.pool, scope).await
    }
}

fn source_error(error: StoreError) -> SourceError {
    match error {
        StoreError::NoOrganisation => SourceError::new(ORGANISATION_MISSING),
        other => SourceError::new(other.to_string()),
    }
}

impl MethodSource for PgMethodSource {
    fn list_enabled_ordered(&self) -> MethodRows<'_> {
        Box::pin(async move { self.rows().await.map_err(source_error) })
    }
}
