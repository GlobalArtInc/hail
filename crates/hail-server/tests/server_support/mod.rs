#![allow(dead_code)]

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use hail_proto::Secret;
use hail_server::passwords::{self, HashSettings, PasswordHasher};
use hail_server::store::OrgScope;
use sqlx::{Connection, PgConnection, PgPool};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

use super::common::TEST_KEK;

pub const HASH: HashSettings = HashSettings {
    memory_kib: 7168,
    iterations: 5,
    parallelism: 1,
    concurrency: 2,
    queue: 8,
    max_password_bytes: 1024,
};
const READY_LIMIT: Duration = Duration::from_secs(60);
const EXIT_LIMIT: Duration = Duration::from_secs(60);
const ORGANISATION_LOCK: i64 = 0x6861_696c_5f6f_7267;
const LOCK_WAIT_LIMIT: Duration = Duration::from_secs(30);

pub fn command(database_url: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hail-server"));
    command
        .env_clear()
        .env("HAIL_DATABASE_URL", database_url)
        .env("HAIL_SECRETS_KEK", TEST_KEK)
        .env("HAIL_SERVER_DRAIN_SECS", "0")
        .env("HAIL_SIGNIN_ARGON2_MEMORY_KIB", HASH.memory_kib.to_string())
        .env("HAIL_SIGNIN_ARGON2_ITERATIONS", HASH.iterations.to_string());
    command
}

pub fn admin_init(database_url: &str, args: &[&str]) -> Output {
    command(database_url)
        .args(["admin", "init"])
        .args(args)
        .output()
        .unwrap()
}

pub fn admin_reset(database_url: &str, args: &[&str]) -> Output {
    command(database_url)
        .args(["admin", "reset-password"])
        .args(args)
        .output()
        .unwrap()
}

pub async fn hold_organisation_lock(database_url: &str) -> PgConnection {
    let mut holder = PgConnection::connect(database_url).await.unwrap();
    sqlx::query("select pg_advisory_lock($1)")
        .bind(ORGANISATION_LOCK)
        .execute(&mut holder)
        .await
        .unwrap();
    holder
}

pub const ORGANISATION_LOCK_WAITERS: &str = "select count(*) from pg_stat_activity \
     where datname = current_database() and wait_event_type = 'Lock' \
     and query ilike '%pg_advisory_xact_lock%'";
pub const APP_USER_WAITERS: &str = "select count(*) from pg_locks \
     where database = (select oid from pg_database where datname = current_database()) \
     and relation = 'app_user'::regclass and not granted";
pub fn organisation_lock_holders_waiting_on_app_user() -> String {
    format!(
        "select count(*) from pg_locks held join pg_locks waiting on waiting.pid = held.pid \
         where held.locktype = 'advisory' and held.granted \
         and held.database = (select oid from pg_database where datname = current_database()) \
         and (held.classid::bigint << 32) | held.objid::bigint = {ORGANISATION_LOCK} \
         and waiting.relation = 'app_user'::regclass and not waiting.granted"
    )
}

pub async fn wait_for_organisation_lock_waiter(pool: &PgPool) {
    wait_for_count(pool, ORGANISATION_LOCK_WAITERS, 1).await;
}

pub async fn wait_for_count(pool: &PgPool, sql: &str, expected: i64) {
    let deadline = Instant::now() + LOCK_WAIT_LIMIT;
    loop {
        let found = count(pool, sql).await;
        if found == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{found} rows instead of {expected} for {sql}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn lock_app_user(database_url: &str) -> PgConnection {
    let mut holder = PgConnection::connect(database_url).await.unwrap();
    for statement in ["begin", "lock table app_user in access exclusive mode"] {
        sqlx::query(statement).execute(&mut holder).await.unwrap();
    }
    holder
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn hasher() -> PasswordHasher {
    PasswordHasher::new(&HASH).unwrap()
}

pub async fn verifies(pool: &PgPool, user_id: Uuid, password: &str) -> bool {
    let scope = OrgScope::single(pool).await.unwrap();
    passwords::verify(pool, &scope, &hasher(), user_id, &Secret::new(password))
        .await
        .unwrap()
}

pub async fn count(pool: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(pool)
        .await
        .unwrap()
}

pub struct Server {
    child: Child,
    pub port: u16,
    stdout: PathBuf,
    stderr: PathBuf,
    _dir: tempfile::TempDir,
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

impl Server {
    pub fn spawn(database_url: &str, env: &[(&str, &str)]) -> Server {
        let port = free_port();
        Server::spawn_on(database_url, &format!("127.0.0.1:{port}"), port, env)
    }

    pub fn spawn_on(database_url: &str, listen: &str, port: u16, env: &[(&str, &str)]) -> Server {
        let dir = tempfile::tempdir().unwrap();
        let stdout = dir.path().join("stdout");
        let stderr = dir.path().join("stderr");
        let child = command(database_url)
            .arg("serve")
            .env("HAIL_SERVER_LISTEN", listen)
            .env("HAIL_SERVER_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
            .envs(env.iter().copied())
            .stdout(File::create(&stdout).unwrap())
            .stderr(File::create(&stderr).unwrap())
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        Server {
            child,
            port,
            stdout,
            stderr,
            _dir: dir,
        }
    }

    pub fn output(&self) -> String {
        format!("{}{}", read(&self.stdout), read(&self.stderr))
    }

    pub async fn get(&self, path: &str) -> Option<(u16, String)> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await.ok()?;
        let request =
            format!("GET {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await.ok()?;
        let status = response.split_whitespace().nth(1)?.parse().ok()?;
        let body = response.split_once("\r\n\r\n")?.1.to_owned();
        Some((status, body))
    }

    pub async fn post(&self, path: &str, body: &str) -> Option<String> {
        self.send("POST", path, body).await
    }

    pub async fn send(&self, method: &str, path: &str, body: &str) -> Option<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await.ok()?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await.ok()?;
        Some(response)
    }

    pub async fn wait_until_ready(&mut self) {
        let deadline = Instant::now() + READY_LIMIT;
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                panic!("server exited early with {exit}:\n{}", self.output());
            }
            if self.get("/readyz").await.map(|reply| reply.0) == Some(200) {
                return;
            }
            assert!(Instant::now() < deadline, "server never became ready");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn wait_for_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + EXIT_LIMIT;
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                return exit;
            }
            assert!(Instant::now() < deadline, "server did not exit in time");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn dev_mode(&self) -> bool {
        let (status, body) = self.get("/.well-known/hail").await.unwrap();
        assert_eq!(status, 200, "{body}");
        let document: serde_json::Value = serde_json::from_str(&body).unwrap();
        document["dev_mode"].as_bool().unwrap()
    }

    pub fn terminate(&self) {
        let signalled = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(signalled.success());
    }

    pub fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
