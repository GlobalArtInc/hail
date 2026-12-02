use std::fs::File;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use hail_server::config::{Config, DiscoveryConfig};
use hail_server::db::{self, Migration};
use hail_server::discovery::DiscoveryState;
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const SLOW_MIGRATION: &str = "select pg_sleep(1);\ncreate table slow_probe (id int);\n";
const HAIL_MIGRATION_0001: &str = include_str!("../migrations/0001_hail_meta.sql");

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    std::env::var("HAIL_TEST_DATABASE_URL")
        .expect("HAIL_TEST_DATABASE_URL must point at a disposable postgres server")
}

struct TestDb {
    name: String,
    url: String,
}

impl TestDb {
    async fn create() -> TestDb {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let name = format!("hail_test_{}_{id}", std::process::id());
        let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("create database \"{name}\"")))
            .execute(&mut admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&admin_url()).unwrap();
        url.set_path(&name);
        TestDb {
            name,
            url: url.to_string(),
        }
    }

    async fn connection(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    async fn pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(2)
            .connect(&self.url)
            .await
            .unwrap()
    }

    async fn drop_database(&self) {
        let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
        sqlx::query(AssertSqlSafe(format!(
            "drop database if exists \"{}\" with (force)",
            self.name
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}

async fn status_at(port: u16, path: &str) -> Option<u16> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!("GET {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await.ok()?;
    response.split_whitespace().nth(1)?.parse().ok()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn count_backends(pool: &PgPool, filter: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!(
        "select count(*) from pg_stat_activity where datname = current_database() and pid <> pg_backend_pid() and {filter}"
    )))
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn wait_for_backends(pool: &PgPool, filter: &str, expected: i64, limit: Duration) {
    let deadline = Instant::now() + limit;
    loop {
        let count = count_backends(pool, filter).await;
        if count == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{count} backends match `{filter}`, expected {expected}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

const APPEAR_LIMIT: Duration = Duration::from_secs(30);
const STOP_LIMIT: Duration = Duration::from_secs(5);

const WAITING_FOR_LOCK: &str = "wait_event_type = 'Lock' and query ilike '%pg_advisory_lock%'";

struct Instance {
    child: Child,
    port: u16,
    log: PathBuf,
    _dir: tempfile::TempDir,
}

impl Instance {
    fn spawn(database_url: &str) -> Instance {
        Instance::spawn_with(database_url, &[("HAIL_SERVER_DRAIN_SECS", "0")])
    }

    fn spawn_with(database_url: &str, extra_env: &[(&str, &str)]) -> Instance {
        Instance::spawn_command("serve", database_url, extra_env)
    }

    fn spawn_command(command: &str, database_url: &str, extra_env: &[(&str, &str)]) -> Instance {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("server.log");
        let child = Command::new(env!("CARGO_BIN_EXE_hail-server"))
            .arg(command)
            .env_clear()
            .env("HAIL_DATABASE_URL", database_url)
            .env("HAIL_SERVER_LISTEN", format!("127.0.0.1:{port}"))
            .env("HAIL_SERVER_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
            .env("HAIL_LOG_LEVEL", "info")
            .envs(extra_env.iter().copied())
            .stdout(File::create(&log).unwrap())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        Instance {
            child,
            port,
            log,
            _dir: dir,
        }
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    async fn status(&self, path: &str) -> Option<u16> {
        status_at(self.port, path).await
    }

    async fn wait_for_status(&mut self, path: &str, expected: u16) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                panic!("server exited early with {exit}:\n{}", self.log_text());
            }
            if self.status(path).await == Some(expected) {
                return;
            }
            if Instant::now() > deadline {
                panic!("{path} never returned {expected}:\n{}", self.log_text());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn signal(&self, name: &str) {
        let signalled = Command::new("kill")
            .args([name, &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(signalled.success());
    }

    fn wait_for_exit(&mut self) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                return exit;
            }
            assert!(Instant::now() < deadline, "server did not exit in time");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn concurrent_migrations_run_once_under_the_advisory_lock() {
    let database = TestDb::create().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("0001_slow.sql"), SLOW_MIGRATION).unwrap();
    let migrator = std::sync::Arc::new(Migrator::new(dir.path()).await.unwrap());

    let local = tokio::task::LocalSet::new();
    let mut runs = Vec::new();
    for _ in 0..6 {
        let migrator = migrator.clone();
        let mut connection = database.connection().await;
        runs.push(local.spawn_local(async move {
            db::migrate(&mut connection, &migrator)
                .await
                .map_err(|e| format!("{e:#}"))
        }));
    }
    local
        .run_until(async {
            for run in runs {
                run.await
                    .unwrap()
                    .expect("a concurrent migration run failed");
            }
        })
        .await;

    let pool = database.pool().await;
    let applied: i64 =
        sqlx::query_scalar("select count(*) from _sqlx_migrations where version = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(applied, 1);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_servers_started_together_apply_migration_0001_once() {
    let database = TestDb::create().await;
    let mut first = Instance::spawn(&database.url);
    let mut second = Instance::spawn(&database.url);
    first.wait_for_status("/readyz", 200).await;
    second.wait_for_status("/readyz", 200).await;

    let pool = database.pool().await;
    let versions: Vec<i64> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(versions, vec![1]);
    let meta_rows: i64 = sqlx::query_scalar("select count(*) from hail_meta")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(meta_rows, 0);
    pool.close().await;
    drop((first, second));
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn readyz_turns_503_when_the_database_goes_away() {
    let database = TestDb::create().await;
    let mut server = Instance::spawn(&database.url);
    server.wait_for_status("/readyz", 200).await;

    database.drop_database().await;

    server.wait_for_status("/readyz", 503).await;
    assert_eq!(server.status("/healthz").await, Some(200));
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sigterm_stops_the_server_cleanly() {
    let database = TestDb::create().await;
    let mut server = Instance::spawn(&database.url);
    server.wait_for_status("/readyz", 200).await;

    server.signal("-TERM");
    let exit = server.wait_for_exit();
    assert!(exit.success(), "exit status {exit}:\n{}", server.log_text());
    assert!(server.log_text().contains("stopped"));
    assert!(!server.log_text().contains("\"ERROR\""));
    drop(server);
    database.drop_database().await;
}

async fn migrator_with(dir: &tempfile::TempDir, files: &[(&str, &str)]) -> Migrator {
    for (name, sql) in files {
        std::fs::write(dir.path().join(name), sql).unwrap();
    }
    let mut migrator = Migrator::new(dir.path()).await.unwrap();
    migrator.set_ignore_missing(true);
    migrator
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn binary_starts_on_a_schema_with_newer_migrations() {
    let database = TestDb::create().await;
    let dir = tempfile::tempdir().unwrap();
    let newer = migrator_with(
        &dir,
        &[
            ("0001_hail_meta.sql", HAIL_MIGRATION_0001),
            ("0002_newer.sql", "create table newer_probe (id int);"),
        ],
    )
    .await;
    newer.run(&mut database.connection().await).await.unwrap();

    let mut server = Instance::spawn(&database.url);
    server.wait_for_status("/readyz", 200).await;
    let log = server.log_text();
    assert!(log.contains("WARN") && log.contains("[2]"), "{log}");
    drop(server);
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unknown_migration_below_the_newest_known_one_fails() {
    let database = TestDb::create().await;
    let full_dir = tempfile::tempdir().unwrap();
    let full = migrator_with(
        &full_dir,
        &[
            ("0001_a.sql", "create table a (id int);"),
            ("0002_b.sql", "create table b (id int);"),
            ("0003_c.sql", "create table c (id int);"),
        ],
    )
    .await;
    full.run(&mut database.connection().await).await.unwrap();

    let holed_dir = tempfile::tempdir().unwrap();
    let holed = migrator_with(
        &holed_dir,
        &[
            ("0001_a.sql", "create table a (id int);"),
            ("0003_c.sql", "create table c (id int);"),
        ],
    )
    .await;
    let error = db::migrate(&mut database.connection().await, &holed)
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("[2]"), "{error:#}");
    database.drop_database().await;
}

async fn sigterm_while_waiting_for_the_migration_lock(command: &str, expected_exit: i32) {
    let database = TestDb::create().await;
    let dir = tempfile::tempdir().unwrap();
    let blocker = migrator_with(&dir, &[("0001_block.sql", "select pg_sleep(60);")]).await;
    let mut holder = database.connection().await;
    let local = tokio::task::LocalSet::new();
    let holding = local.spawn_local(async move { db::migrate(&mut holder, &blocker).await });
    let pool = database.pool().await;
    local
        .run_until(async {
            wait_for_backends(&pool, "query ilike '%pg_sleep(60)%'", 1, APPEAR_LIMIT).await;

            let mut server =
                Instance::spawn_command(command, &database.url, &[("HAIL_SERVER_DRAIN_SECS", "0")]);
            wait_for_backends(&pool, WAITING_FOR_LOCK, 1, APPEAR_LIMIT).await;
            if command == "serve" {
                assert_eq!(server.status("/healthz").await, Some(200));
                assert_eq!(server.status("/readyz").await, Some(503));
            }
            let signalled = Instant::now();
            server.signal("-TERM");
            let exit = server.wait_for_exit();
            assert!(signalled.elapsed() < STOP_LIMIT);
            assert_eq!(exit.code(), Some(expected_exit), "{}", server.log_text());
            wait_for_backends(&pool, WAITING_FOR_LOCK, 0, STOP_LIMIT).await;
        })
        .await;

    holding.abort();
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn serve_exits_quickly_on_sigterm_while_waiting_for_the_migration_lock() {
    sigterm_while_waiting_for_the_migration_lock("serve", 0).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn migrate_exits_quickly_on_sigterm_while_waiting_for_the_migration_lock() {
    sigterm_while_waiting_for_the_migration_lock("migrate", 1).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn interrupted_migration_cancels_its_backend() {
    let database = TestDb::create().await;
    let dir = tempfile::tempdir().unwrap();
    let slow = migrator_with(&dir, &[("0001_slow.sql", "select pg_sleep(30);")]).await;
    let config = Config::load(
        None,
        &[("HAIL_DATABASE_URL".to_owned(), database.url.clone())]
            .into_iter()
            .collect(),
    )
    .unwrap();
    let pool = database.pool().await;
    let sleeping = "query ilike '%pg_sleep(30)%'";
    let outcome = db::migrate_until(&config.database, &slow, async {
        wait_for_backends(&pool, sleeping, 1, APPEAR_LIMIT).await;
    })
    .await
    .unwrap();
    assert!(matches!(outcome, Migration::Interrupted));
    wait_for_backends(&pool, sleeping, 0, STOP_LIMIT).await;
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn metrics_listen_removes_metrics_from_the_main_port() {
    let database = TestDb::create().await;
    let metrics_port = free_port();
    let mut server = Instance::spawn_with(
        &database.url,
        &[
            ("HAIL_SERVER_DRAIN_SECS", "0"),
            (
                "HAIL_SERVER_METRICS_LISTEN",
                &format!("127.0.0.1:{metrics_port}"),
            ),
        ],
    );
    server.wait_for_status("/readyz", 200).await;
    assert_eq!(server.status("/metrics").await, Some(404));
    assert_eq!(status_at(metrics_port, "/metrics").await, Some(200));
    drop(server);
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sigterm_reports_not_ready_while_draining_then_stops() {
    let database = TestDb::create().await;
    let mut server = Instance::spawn_with(&database.url, &[("HAIL_SERVER_DRAIN_SECS", "3")]);
    server.wait_for_status("/readyz", 200).await;

    server.signal("-TERM");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.status("/readyz").await, Some(503));
    assert_eq!(server.status("/healthz").await, Some(200));
    let exit = server.wait_for_exit();
    assert!(exit.success(), "exit status {exit}:\n{}", server.log_text());
    drop(server);
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn second_signal_exits_immediately() {
    let database = TestDb::create().await;
    let mut server = Instance::spawn_with(&database.url, &[("HAIL_SERVER_DRAIN_SECS", "30")]);
    server.wait_for_status("/readyz", 200).await;

    server.signal("-TERM");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let signalled = Instant::now();
    server.signal("-INT");
    let exit = server.wait_for_exit();
    assert!(signalled.elapsed() < Duration::from_secs(1));
    assert_eq!(exit.code(), Some(1));
    drop(server);
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn half_open_connection_does_not_hold_shutdown() {
    let database = TestDb::create().await;
    let mut server = Instance::spawn(&database.url);
    server.wait_for_status("/readyz", 200).await;
    let mut half_open = TcpStream::connect(("127.0.0.1", server.port))
        .await
        .unwrap();
    half_open
        .write_all(b"GET /healthz HTTP/1.1\r\n")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let signalled = Instant::now();
    server.signal("-TERM");
    let exit = server.wait_for_exit();
    assert!(signalled.elapsed() < Duration::from_secs(3));
    assert!(exit.success(), "exit status {exit}:\n{}", server.log_text());
    drop(half_open);
    drop(server);
    database.drop_database().await;
}

async fn readyz_status(router: &axum::Router) -> u16 {
    use tower::ServiceExt;
    let request = axum::http::Request::get("/readyz")
        .body(axum::body::Body::empty())
        .unwrap();
    router
        .clone()
        .oneshot(request)
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn readyz_caches_the_database_check_and_draining_wins() {
    let database = TestDb::create().await;
    let state = AppState {
        pool: database.pool().await,
        metrics: std::sync::Arc::new(Metrics::new().unwrap()),
        readiness: std::sync::Arc::new(Readiness::new()),
        discovery: DiscoveryState::without_methods(DiscoveryConfig::new(
            "https://hail.example.com".parse().unwrap(),
        )),
    };
    let router = http::main_router(state.clone(), true);
    state.readiness.set_serving();
    assert_eq!(readyz_status(&router).await, 200);
    state.readiness.set_draining();
    assert_eq!(readyz_status(&router).await, 503);

    state.readiness.set_serving();
    state.pool.close().await;
    assert_eq!(readyz_status(&router).await, 200);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(readyz_status(&router).await, 503);
    database.drop_database().await;
}
