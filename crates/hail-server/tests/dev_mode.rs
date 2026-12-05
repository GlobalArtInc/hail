mod common;
mod server_support;

use common::TestDb;
use hail_server::store::{OrgScope, organisations, users};
use server_support::{
    Server, admin_init, admin_reset, count, free_port, hold_organisation_lock, text, verifies,
    wait_for_organisation_lock_waiter,
};
use sqlx::PgPool;

const DEV: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1")];
const DEV_REMOTE: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1"), ("HAIL_DEV_MODE_ALLOW_REMOTE", "1")];
const USERS: &str = "select count(*) from app_user";
const DEV_AUDITS: &str = "select count(*) from audit_event where action = 'dev_mode_enabled' \
                          and actor = 'system' and details = '{\"allow_remote\": false}'";
const REMOTE_AUDITS: &str = "select count(*) from audit_event where action = 'dev_mode_enabled' \
                             and actor = 'system' and details = '{\"allow_remote\": true}'";
const CHALLENGE: &str = "/oauth/challenge";
const TOKEN: &str = "/oauth/token";

async fn seeded_by_dev_mode(database: &TestDb) {
    let mut dev = Server::spawn(&database.url, DEV);
    dev.wait_until_ready().await;
    dev.stop();
}

fn status(response: &str) -> u16 {
    response.split_whitespace().nth(1).unwrap().parse().unwrap()
}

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
async fn production_refuses_a_renamed_development_account_until_its_password_is_reset() {
    let database = TestDb::create().await;
    seeded_by_dev_mode(&database).await;
    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    sqlx::query("update app_user set email = 'ops@example.com' where org_id = $1 and dev_seeded")
        .bind(scope.org_id())
        .execute(&pool)
        .await
        .unwrap();

    let mut refused = Server::spawn(&database.url, &[]);
    assert!(!refused.wait_for_exit().await.success());
    let output = refused.output();
    assert!(
        output.contains("hail-server admin reset-password --email \"ops@example.com\""),
        "{output}"
    );

    let reset = admin_reset(&database.url, &["--email", "ops@example.com"]);
    let stdout = text(&reset.stdout);
    assert!(reset.status.success(), "{stdout}{}", text(&reset.stderr));
    let password = stdout
        .lines()
        .find_map(|line| line.strip_prefix("one-time password: "))
        .unwrap();
    let admin = users::find_by_email(&pool, &scope, "ops@example.com")
        .await
        .unwrap()
        .unwrap();
    assert!(admin.must_change_password);
    assert!(verifies(&pool, admin.id, password).await);
    assert!(!verifies(&pool, admin.id, "admin").await);

    let mut production = Server::spawn(&database.url, &[]);
    production.wait_until_ready().await;
    assert!(!production.dev_mode().await);
    let challenge = production.post(CHALLENGE, "{}").await.unwrap();
    assert_ne!(status(&challenge), 503, "{challenge}");
    production.stop();
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_starting_server_answers_503_on_sign_in_and_token_routes() {
    let database = TestDb::create().await;
    seeded_by_dev_mode(&database).await;
    let pool = database.pool().await;
    let holder = hold_organisation_lock(&database.url).await;
    let server = Server::spawn(&database.url, &[]);
    wait_for_organisation_lock_waiter(&pool).await;

    assert_eq!(server.get("/healthz").await.map(|reply| reply.0), Some(200));
    assert_eq!(server.get("/readyz").await.map(|reply| reply.0), Some(503));
    for path in [CHALLENGE, TOKEN, "/api/v1/me/device"] {
        let response = server.post(path, "{}").await.unwrap();
        assert_eq!(status(&response), 503, "{path}: {response}");
        assert!(
            response
                .to_ascii_lowercase()
                .contains("\r\nretry-after: 5\r\n"),
            "{path}: {response}"
        );
    }
    let (_, metrics) = server.get("/metrics").await.unwrap();
    assert!(metrics.contains("\nhail_dev_mode 0\n"), "{metrics}");
    server.stop();
    drop(holder);
    let sessions = "select count(*) from session";
    assert_eq!(count(&pool, sessions).await, 0);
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

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn dev_mode_with_allow_remote_listens_on_all_addresses_and_audits_the_flag() {
    let database = TestDb::create().await;
    let port = free_port();
    let mut server = Server::spawn_on(&database.url, &format!("0.0.0.0:{port}"), port, DEV_REMOTE);
    server.wait_until_ready().await;
    assert!(server.dev_mode().await);
    let output = server.output();
    assert!(
        output
            .contains("accepts connections from other hosts because HAIL_DEV_MODE_ALLOW_REMOTE=1"),
        "{output}"
    );
    server.stop();
    let pool = database.pool().await;
    assert_eq!(count(&pool, REMOTE_AUDITS).await, 1);
    assert_eq!(count(&pool, DEV_AUDITS).await, 0);
    pool.close().await;
    database.drop_database().await;
}
