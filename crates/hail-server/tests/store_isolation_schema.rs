mod common;
mod isolation_support;

use common::TestDb;
use hail_server::store::{self, OrgScope, StoreError};
use isolation_support::{OWNED_TABLES, foreign_organisation, own_organisation};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn scope_requires_exactly_one_organisation() {
    let (database, pool) = TestDb::migrated().await;
    assert!(matches!(
        OrgScope::single(&pool).await,
        Err(StoreError::NoOrganisation)
    ));
    let created = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    assert_eq!(OrgScope::single(&pool).await.unwrap(), created);
    foreign_organisation(&pool).await;
    assert!(matches!(
        OrgScope::single(&pool).await,
        Err(StoreError::SeveralOrganisations)
    ));
    assert!(matches!(
        store::ensure_single_organisation(&pool, "Own", "own").await,
        Err(StoreError::SeveralOrganisations)
    ));
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn concurrent_ensure_creates_one_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let wide = database.wide_pool(8).await;
    let mut tasks = Vec::new();
    for index in 0..8 {
        let wide = wide.clone();
        tasks.push(tokio::spawn(async move {
            store::ensure_single_organisation(
                &wide,
                &format!("Org {index}"),
                &format!("org-{index}"),
            )
            .await
            .unwrap()
        }));
    }
    let mut scopes = Vec::new();
    for task in tasks {
        scopes.push(task.await.unwrap());
    }
    assert!(scopes.iter().all(|scope| *scope == scopes[0]));
    let count: i64 = sqlx::query_scalar("select count(*) from organisation")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    wide.close().await;
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn foreign_keys_reject_links_across_organisations() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let f = foreign_organisation(&pool).await;
    let cross_links: [(&str, Vec<Uuid>); 3] = [
        (
            "insert into policy (id, org_id, scope, scope_id) values ($1, $2, 'user', $3)",
            vec![Uuid::now_v7(), scope.org_id(), f.user],
        ),
        (
            "insert into group_member (org_id, group_id, user_id) values ($1, $2, $3)",
            vec![scope.org_id(), f.group, own_user.id],
        ),
        (
            "insert into session (id, org_id, user_id, device_id, client_id, expires_at) \
             values ($1, $2, $3, $4, 'hail-desktop', now() + interval '1 day')",
            vec![Uuid::now_v7(), scope.org_id(), own_user.id, f.device],
        ),
    ];
    for (sql, ids) in cross_links {
        let mut query = sqlx::query(sql);
        for id in ids {
            query = query.bind(id);
        }
        let error = query.execute(&pool).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23503"),
            "{sql}"
        );
    }
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn every_organisation_owned_table_is_bound_to_its_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let unbound: Vec<String> = sqlx::query_scalar(
        "select c.relname::text from pg_class c join pg_namespace n on n.oid = c.relnamespace \
         where n.nspname = 'public' and c.relkind = 'r' \
         and c.relname not in ('organisation', 'hail_meta', '_sqlx_migrations') \
         and not exists (select 1 from pg_constraint k join pg_attribute a \
           on a.attrelid = k.conrelid and a.attnum = k.conkey[1] \
           where k.conrelid = c.oid and k.contype = 'f' and k.confrelid = 'organisation'::regclass \
           and array_length(k.conkey, 1) = 1 and a.attname = 'org_id' and a.attnotnull) \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(unbound.is_empty(), "tables without org_id: {unbound:?}");

    let unscoped: Vec<String> = sqlx::query_scalar(
        "select k.conname::text from pg_constraint k \
         where k.contype = 'f' and k.connamespace = 'public'::regnamespace \
         and k.confrelid <> 'organisation'::regclass \
         and not exists (select 1 from unnest(k.conkey) with ordinality as l(attnum, pos) \
           join unnest(k.confkey) with ordinality as r(attnum, pos) using (pos) \
           join pg_attribute la on la.attrelid = k.conrelid and la.attnum = l.attnum \
           join pg_attribute ra on ra.attrelid = k.confrelid and ra.attnum = r.attnum \
           where la.attname = 'org_id' and ra.attname = 'org_id') \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        unscoped.is_empty(),
        "foreign keys without org_id: {unscoped:?}"
    );

    let tables: Vec<String> = sqlx::query_scalar(
        "select relname::text from pg_class where relnamespace = 'public'::regnamespace \
         and relkind = 'r' and relname not in ('organisation', 'hail_meta', '_sqlx_migrations') \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut owned: Vec<&str> = OWNED_TABLES.to_vec();
    owned.sort();
    assert_eq!(
        tables, owned,
        "the isolation fingerprint must cover every table"
    );
    pool.close().await;
    database.drop_database().await;
}
