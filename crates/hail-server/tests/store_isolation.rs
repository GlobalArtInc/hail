mod common;

use common::TestDb;
use hail_server::store::{self, OrgScope, StoreError, audit, devices, groups, sessions, users};
use serde_json::json;
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

struct Foreign {
    user: Uuid,
    device: Uuid,
    session: Uuid,
    group: Uuid,
}

async fn foreign_organisation(pool: &PgPool) -> Foreign {
    let org = Uuid::now_v7();
    let foreign = Foreign {
        user: Uuid::now_v7(),
        device: Uuid::now_v7(),
        session: Uuid::now_v7(),
        group: Uuid::now_v7(),
    };
    sqlx::query(
        "with o as (insert into organisation (id, name, slug) values ($1, 'Other', 'other') returning id), \
         u as (insert into app_user (id, org_id, email) select $2, id, 'bob@other.test' from o returning id), \
         g as (insert into app_group (id, org_id, name) select $5, id, 'other staff' from o), \
         d as (insert into device (id, org_id, user_id, client_id, platform, app_version, core_version) \
           select $3, o.id, u.id, 'hail-desktop', 'macos', '1.0.0', '1.0.0' from o, u), \
         s as (insert into session (id, org_id, user_id, device_id, client_id, expires_at) \
           select $4, o.id, u.id, $3, 'hail-desktop', now() + interval '1 day' from o, u) \
         insert into audit_event (id, org_id, actor, action) select gen_random_uuid(), id, 'system', 'other.event' from o",
    )
    .bind(org)
    .bind(foreign.user)
    .bind(foreign.device)
    .bind(foreign.session)
    .bind(foreign.group)
    .execute(pool)
    .await
    .unwrap();
    foreign
}

async fn own_organisation(pool: &PgPool) -> (OrgScope, users::User) {
    let scope = store::ensure_single_organisation(pool, "Own", "own")
        .await
        .unwrap();
    let user = users::create(
        pool,
        &scope,
        &users::NewUser {
            email: "alice@own.test".to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        },
    )
    .await
    .unwrap();
    (scope, user)
}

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
    let wide = sqlx::postgres::PgPoolOptions::new()
        .max_connections(8)
        .connect(&database.url)
        .await
        .unwrap();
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
async fn repositories_neither_read_nor_change_another_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    audit::append(
        &pool,
        &scope,
        &audit::NewAuditEvent {
            actor: "system".to_owned(),
            action: "own.event".to_owned(),
            target: None,
            details: json!({}),
        },
    )
    .await
    .unwrap();
    let other = foreign_organisation(&pool).await;

    assert_eq!(
        users::find_by_id(&pool, &scope, other.user).await.unwrap(),
        None
    );
    assert_eq!(
        users::find_by_email(&pool, &scope, "bob@other.test")
            .await
            .unwrap(),
        None
    );
    let listed: Vec<Uuid> = users::list(&pool, &scope)
        .await
        .unwrap()
        .iter()
        .map(|user| user.id)
        .collect();
    assert_eq!(listed, vec![own_user.id]);
    assert!(matches!(
        users::disable(&pool, &scope, other.user).await,
        Err(StoreError::NotFound)
    ));

    assert_eq!(
        devices::find(&pool, &scope, other.device).await.unwrap(),
        None
    );
    assert!(
        devices::active_for_user(&pool, &scope, other.user)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        devices::revoke(&pool, &scope, other.device).await,
        Err(StoreError::NotFound)
    ));
    assert!(matches!(
        devices::touch(&pool, &scope, other.device, "9.9.9", "9.9.9").await,
        Err(StoreError::NotFound)
    ));

    assert_eq!(
        sessions::find(&pool, &scope, other.session).await.unwrap(),
        None
    );
    assert!(
        sessions::list_for_user(&pool, &scope, other.user)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        sessions::revoke(&pool, &scope, other.session).await,
        Err(StoreError::NotFound)
    ));
    assert_eq!(
        sessions::revoke_for_device(&pool, &scope, other.device)
            .await
            .unwrap(),
        0
    );

    let actions: Vec<String> = audit::page(&pool, &scope, None, 10)
        .await
        .unwrap()
        .into_iter()
        .map(|event| event.action)
        .collect();
    assert_eq!(actions, vec!["own.event".to_owned()]);

    let untouched: (String, String, String, bool) = sqlx::query_as(
        "select u.status, d.status, d.app_version, s.revoked_at is null \
         from app_user u join device d on d.user_id = u.id join session s on s.device_id = d.id \
         where u.id = $1",
    )
    .bind(other.user)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        untouched,
        (
            "active".to_owned(),
            "active".to_owned(),
            "1.0.0".to_owned(),
            true
        )
    );
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn foreign_keys_reject_links_across_organisations() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let other = foreign_organisation(&pool).await;

    let device = devices::NewDevice {
        user_id: other.user,
        client_id: "hail-desktop".to_owned(),
        platform: "macos".to_owned(),
        app_version: "1.0.0".to_owned(),
        core_version: "1.0.0".to_owned(),
        model: None,
        os_version: None,
    };
    assert!(matches!(
        devices::create(&pool, &scope, &device).await,
        Err(StoreError::Reference { .. })
    ));
    let own_group = groups::create(&pool, &scope, "staff", groups::GroupSource::Local)
        .await
        .unwrap();
    assert!(matches!(
        groups::add_member(&pool, &scope, own_group.id, other.user).await,
        Err(StoreError::Reference { .. })
    ));
    assert!(matches!(
        groups::add_member(&pool, &scope, other.group, own_user.id).await,
        Err(StoreError::Reference { .. })
    ));
    assert!(matches!(
        sessions::create(
            &pool,
            &scope,
            &sessions::NewSession {
                user_id: own_user.id,
                device_id: Some(other.device),
                client_id: "hail-desktop".to_owned(),
                expires_at: OffsetDateTime::now_utc() + Duration::days(1),
            },
        )
        .await,
        Err(StoreError::Reference { .. })
    ));

    let raw =
        sqlx::query("insert into policy (id, org_id, scope, scope_id) values ($1, $2, 'user', $3)")
            .bind(Uuid::now_v7())
            .bind(scope.org_id())
            .bind(other.user)
            .execute(&pool)
            .await
            .unwrap_err();
    assert_eq!(
        raw.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23503")
    );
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
    pool.close().await;
    database.drop_database().await;
}
