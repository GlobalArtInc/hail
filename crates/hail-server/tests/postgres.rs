use std::fs::File;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use hail_server::db;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const SLOW_MIGRATION: &str = "select pg_sleep(1);\ncreate table slow_probe (id int);\n";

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

struct Instance {
    child: Child,
    port: u16,
    log: PathBuf,
    _dir: tempfile::TempDir,
}

impl Instance {
    fn spawn(database_url: &str) -> Instance {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("server.log");
        let child = Command::new(env!("CARGO_BIN_EXE_hail-server"))
            .arg("serve")
            .env_clear()
            .env("HAIL_DATABASE_URL", database_url)
            .env("HAIL_SERVER_LISTEN", format!("127.0.0.1:{port}"))
            .env("HAIL_LOG_LEVEL", "info")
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
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await.ok()?;
        let request =
            format!("GET {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await.ok()?;
        response.split_whitespace().nth(1)?.parse().ok()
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

    let mut runs = Vec::new();
    for _ in 0..6 {
        let migrator = migrator.clone();
        let pool = database.pool().await;
        runs.push(tokio::spawn(async move {
            db::migrate(&pool, &migrator)
                .await
                .map_err(|e| format!("{e:#}"))
        }));
    }
    for run in runs {
        run.await
            .unwrap()
            .expect("a concurrent migration run failed");
    }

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

    let signalled = Command::new("kill")
        .args(["-TERM", &server.child.id().to_string()])
        .status()
        .unwrap();
    assert!(signalled.success());
    let exit = server.wait_for_exit();
    assert!(exit.success(), "exit status {exit}:\n{}", server.log_text());
    assert!(server.log_text().contains("stopped"));
    assert!(!server.log_text().contains("\"ERROR\""));
    drop(server);
    database.drop_database().await;
}
