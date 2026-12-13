use sqlx::{PgExecutor, PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::StoreError;

const ORGANISATION_LOCK: i64 = 0x6861_696c_5f6f_7267;
const PUSH_HANDLE_LOCK: i32 = 0x7075_7368;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgScope {
    org_id: Uuid,
}

impl OrgScope {
    pub async fn single<'c>(db: impl PgExecutor<'c>) -> Result<OrgScope, StoreError> {
        let ids: Vec<Uuid> = sqlx::query_scalar("select id from organisation limit 2")
            .fetch_all(db)
            .await?;
        OrgScope::from_ids(&ids)
    }

    pub fn org_id(&self) -> Uuid {
        self.org_id
    }

    fn from_ids(ids: &[Uuid]) -> Result<OrgScope, StoreError> {
        match ids {
            [] => Err(StoreError::NoOrganisation),
            [org_id] => Ok(OrgScope { org_id: *org_id }),
            _ => Err(StoreError::SeveralOrganisations),
        }
    }
}

pub(super) async fn lock_push_handle<'c>(
    db: impl PgExecutor<'c>,
    handle: &str,
) -> Result<(), StoreError> {
    sqlx::query("select pg_advisory_xact_lock($1, hashtext($2))")
        .bind(PUSH_HANDLE_LOCK)
        .bind(handle)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn ensure_single_organisation(
    pool: &PgPool,
    name: &str,
    slug: &str,
) -> Result<OrgScope, StoreError> {
    let mut tx = pool.begin().await?;
    let (scope, _) = ensure_single_organisation_in(&mut tx, name, slug).await?;
    tx.commit().await?;
    Ok(scope)
}

pub async fn ensure_single_organisation_in(
    tx: &mut Transaction<'_, Postgres>,
    name: &str,
    slug: &str,
) -> Result<(OrgScope, bool), StoreError> {
    sqlx::query("select pg_advisory_xact_lock($1)")
        .bind(ORGANISATION_LOCK)
        .execute(&mut **tx)
        .await?;
    let ids: Vec<Uuid> = sqlx::query_scalar("select id from organisation limit 2")
        .fetch_all(&mut **tx)
        .await?;
    match OrgScope::from_ids(&ids) {
        Err(StoreError::NoOrganisation) => {
            let org_id = Uuid::now_v7();
            sqlx::query("insert into organisation (id, name, slug) values ($1, $2, $3)")
                .bind(org_id)
                .bind(name)
                .bind(slug)
                .execute(&mut **tx)
                .await?;
            Ok((OrgScope { org_id }, true))
        }
        other => Ok((other?, false)),
    }
}
