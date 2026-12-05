mod common;
mod server_support;

use common::TestDb;
use hail_proto::Secret;
use hail_server::passwords;
use hail_server::store::{OrgScope, organisations, users};
use server_support::{Server, admin_init, count, hasher, verifies};
use sqlx::PgPool;

const DEV: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1")];
const USERS: &str = "select count(*) from app_user";
const DEV_AUDITS: &str = "select count(*) from audit_event where action = 'dev_mode_enabled' \
                          and actor = 'system' and details = '{\"allow_remote\": false}'";

async fn dev_admin(pool: &PgPool) -> Option<users::User> {
    let scope = OrgScope::single(pool).await.unwrap();
    users::find_by_email(pool, &scope, "admin").await.unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_production_start_creates_no_account_and_reports_no_dev_mode() {
    let database = TestDb::create().await;
    let mut server = Server::spawn(&database.url, &[]);
    server.wait_until_ready().await;
    assert!(!server.dev_mode().await);
    let (_, metrics) = server.get("/metrics").await.unwrap();
    assert!(metrics.contains("\nhail_dev_mode 0\n"), "{metrics}");
    server.stop();
    let pool = database.pool().await;
    assert_eq!(count(&pool, USERS).await, 0);
    assert_eq!(
        count(
            &pool,
            "select count(*) from audit_event where action = 'dev_mode_enabled'"
        )
        .await,
        0
    );
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn dev_mode_seeds_admin_on_an_empty_database_and_audits_every_start() {
    let database = TestDb::create().await;
    let mut first = Server::spawn(&database.url, DEV);
    first.wait_until_ready().await;
    assert!(first.dev_mode().await);
    let (_, metrics) = first.get("/metrics").await.unwrap();
    assert!(metrics.contains("\nhail_dev_mode 1\n"), "{metrics}");
    assert!(first.output().contains("development mode is on"));
    first.stop();

    let pool = database.pool().await;
    let admin = dev_admin(&pool).await.unwrap();
    assert!(admin.dev_seeded);
    assert!(!admin.must_change_password);
    assert!(verifies(&pool, admin.id, "admin").await);
    let scope = OrgScope::single(&pool).await.unwrap();
    let organisation = organisations::get(&pool, &scope).await.unwrap();
    assert_eq!(organisation.name, "Development");
    assert_eq!(count(&pool, DEV_AUDITS).await, 1);

    let mut second = Server::spawn(&database.url, DEV);
    second.wait_until_ready().await;
    second.stop();
    assert_eq!(count(&pool, USERS).await, 1);
    assert_eq!(count(&pool, DEV_AUDITS).await, 2);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn dev_mode_seeds_nothing_when_an_account_exists() {
    let database = TestDb::create().await;
    assert!(
        admin_init(&database.url, &["--email", "ada@example.com"])
            .status
            .success()
    );
    let mut server = Server::spawn(&database.url, DEV);
    server.wait_until_ready().await;
    assert!(server.dev_mode().await);
    server.stop();
    let pool = database.pool().await;
    assert!(dev_admin(&pool).await.is_none());
    assert_eq!(count(&pool, USERS).await, 1);
    assert_eq!(count(&pool, DEV_AUDITS).await, 1);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn production_refuses_to_start_while_the_development_password_verifies() {
    let database = TestDb::create().await;
    let mut dev = Server::spawn(&database.url, DEV);
    dev.wait_until_ready().await;
    dev.stop();

    let mut refused = Server::spawn(&database.url, &[]);
    assert!(!refused.wait_for_exit().await.success());
    let output = refused.output();
    assert!(
        output.contains("hail-server admin reset-password"),
        "{output}"
    );

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let admin = dev_admin(&pool).await.unwrap();
    passwords::set_password(
        &pool,
        &scope,
        &hasher(),
        admin.id,
        &Secret::new("a new development password"),
        false,
    )
    .await
    .unwrap();
    let mut production = Server::spawn(&database.url, &[]);
    production.wait_until_ready().await;
    assert!(!production.dev_mode().await);
    production.stop();
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn dev_mode_refuses_a_non_loopback_listener_before_touching_the_database() {
    let database = TestDb::create().await;
    let mut server = Server::spawn_on(&database.url, "192.0.2.1:9", 9, DEV);
    assert!(!server.wait_for_exit().await.success());
    assert!(
        server.output().contains("HAIL_DEV_MODE_ALLOW_REMOTE=1"),
        "{}",
        server.output()
    );
    let pool = database.pool().await;
    let migrated: bool = sqlx::query_scalar("select to_regclass('organisation') is not null")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!migrated);
    pool.close().await;
    database.drop_database().await;
}
