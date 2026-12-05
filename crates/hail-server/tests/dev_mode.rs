mod common;
mod server_support;

use std::future::Future;
use std::time::{Duration, Instant};

use common::TestDb;
use hail_proto::Secret;
use hail_server::passwords;
use hail_server::store::users::{NewUser, UserStatus};
use hail_server::store::{OrgScope, organisations, users};
use server_support::{
    APP_USER_WAITERS, Server, admin_init, admin_reset, count, free_port, hasher,
    hold_organisation_lock, lock_app_user, text, verifies, wait_for_count,
    wait_for_organisation_lock_waiter,
};
use sqlx::PgPool;

const DEV: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1")];
const DEV_REMOTE: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1"), ("HAIL_DEV_MODE_ALLOW_REMOTE", "1")];
const DEV_REMOTE_METRICS: &[(&str, &str)] = &[
    ("HAIL_DEV_MODE", "1"),
    ("HAIL_SERVER_METRICS_LISTEN", "192.0.2.1:9"),
];
const USERS: &str = "select count(*) from app_user";
const DEV_AUDITS: &str = "select count(*) from audit_event where action = 'dev_mode_enabled' \
                          and actor = 'system' and details = '{\"allow_remote\": false}'";
const REMOTE_AUDITS: &str = "select count(*) from audit_event where action = 'dev_mode_enabled' \
                             and actor = 'system' and details = '{\"allow_remote\": true}'";
const CHALLENGE: &str = "/oauth/challenge";
const TOKEN: &str = "/oauth/token";
const SESSIONS: &str = "select count(*) from session";
const REPLY_LIMIT: Duration = Duration::from_secs(10);
const STOP_LIMIT: Duration = Duration::from_secs(5);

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

    add_dev_account(
        &pool,
        &scope,
        "lab@example.com",
        "a lab password",
        UserStatus::Active,
    )
    .await;
    add_dev_account(
        &pool,
        &scope,
        "old@example.com",
        "admin",
        UserStatus::Disabled,
    )
    .await;
    let mut refused = Server::spawn(&database.url, &[]);
    assert!(!refused.wait_for_exit().await.success());
    let output = refused.output();
    assert!(output.contains("--email \"old@example.com\""), "{output}");
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn production_refuses_to_start_when_it_cannot_check_a_development_account() {
    let database = TestDb::create().await;
    seeded_by_dev_mode(&database).await;
    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let broken =
        sqlx::query("update user_password set hash = '$argon2id$broken' where org_id = $1")
            .bind(scope.org_id())
            .execute(&pool)
            .await
            .unwrap();
    assert_eq!(broken.rows_affected(), 1);

    let mut refused = Server::spawn(&database.url, &[]);
    assert!(!refused.wait_for_exit().await.success());
    let output = refused.output();
    assert!(
        output.contains("cannot check for development accounts"),
        "{output}"
    );
    assert_eq!(count(&pool, SESSIONS).await, 0);
    pool.close().await;
    database.drop_database().await;
}

async fn add_dev_account(
    pool: &PgPool,
    scope: &OrgScope,
    email: &str,
    password: &str,
    status: UserStatus,
) {
    let account = NewUser {
        email: email.to_owned(),
        display_name: None,
        attributes: serde_json::json!({}),
        must_change_password: false,
        dev_seeded: true,
    };
    let user = users::create(pool, scope, &account).await.unwrap();
    let password = Secret::new(password);
    passwords::set_password(pool, scope, &hasher(), user.id, &password, false)
        .await
        .unwrap();
    users::set_status(pool, scope, user.id, status)
        .await
        .unwrap();
}

async fn assert_only_open_paths_answer(server: &Server) {
    assert_eq!(server.get("/healthz").await.map(|reply| reply.0), Some(200));
    assert_eq!(server.get("/readyz").await.map(|reply| reply.0), Some(503));
    for path in [CHALLENGE, TOKEN, "/api/v1/me/device"] {
        let response = within_limit(server.post(path, "{}")).await;
        assert_eq!(status(&response), 503, "{path}: {response}");
        assert!(gate_retry(&response), "{path}: {response}");
    }
    let discovery = within_limit(server.send("GET", "/.well-known/hail", "")).await;
    assert_eq!(status(&discovery), 200, "{discovery}");
    assert!(!gate_retry(&discovery), "{discovery}");
    let (_, metrics) = server.get("/metrics").await.unwrap();
    assert!(metrics.contains("\nhail_dev_mode 0\n"), "{metrics}");
}

async fn within_limit(reply: impl Future<Output = Option<String>>) -> String {
    tokio::time::timeout(REPLY_LIMIT, reply)
        .await
        .expect("no reply in time")
        .unwrap()
}

fn gate_retry(response: &str) -> bool {
    response
        .to_ascii_lowercase()
        .contains("\r\nretry-after: 5\r\n")
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_server_in_bootstrap_answers_503_on_sign_in_and_token_routes() {
    let database = TestDb::create().await;
    seeded_by_dev_mode(&database).await;
    let pool = database.pool().await;
    let holder = hold_organisation_lock(&database.url).await;
    let server = Server::spawn(&database.url, &[]);
    wait_for_organisation_lock_waiter(&pool).await;
    assert_only_open_paths_answer(&server).await;
    server.stop();
    drop(holder);
    assert_eq!(count(&pool, SESSIONS).await, 0);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_server_running_the_production_guard_answers_503_on_sign_in_and_token_routes() {
    let database = TestDb::create().await;
    seeded_by_dev_mode(&database).await;
    let pool = database.pool().await;
    let holder = lock_app_user(&database.url).await;
    let mut server = Server::spawn(&database.url, &[]);
    wait_for_count(&pool, APP_USER_WAITERS, 1).await;
    assert_only_open_paths_answer(&server).await;
    drop(holder);
    assert!(!server.wait_for_exit().await.success());
    assert!(server.output().contains("development password"));
    assert_eq!(count(&pool, SESSIONS).await, 0);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sigterm_while_the_production_guard_waits_exits_quickly_and_releases_the_backend() {
    let database = TestDb::create().await;
    seeded_by_dev_mode(&database).await;
    let pool = database.pool().await;
    let holder = lock_app_user(&database.url).await;
    let mut server = Server::spawn(&database.url, &[]);
    wait_for_count(&pool, APP_USER_WAITERS, 1).await;

    let signalled = Instant::now();
    server.terminate();
    let exit = server.wait_for_exit().await;
    assert!(signalled.elapsed() < STOP_LIMIT, "{}", server.output());
    assert_eq!(exit.code(), Some(0), "{}", server.output());
    wait_for_count(&pool, APP_USER_WAITERS, 0).await;
    drop(holder);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn dev_mode_refuses_a_non_loopback_listener_before_touching_the_database() {
    let database = TestDb::create().await;
    let port = free_port();
    let loopback = format!("127.0.0.1:{port}");
    let cases = [
        ("192.0.2.1:9", DEV, "server.listen"),
        (
            loopback.as_str(),
            DEV_REMOTE_METRICS,
            "server.metrics_listen",
        ),
    ];
    for (listen, env, key) in cases {
        let mut server = Server::spawn_on(&database.url, listen, port, env);
        assert!(!server.wait_for_exit().await.success());
        let output = server.output();
        assert!(
            output.contains(&format!("{key} is 192.0.2.1:9"))
                && output.contains("HAIL_DEV_MODE_ALLOW_REMOTE=1"),
            "{output}"
        );
    }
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
