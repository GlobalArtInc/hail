mod common;

use std::fs::File;
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use common::TestDb;
use hail_proto::discovery::DiscoveryDocument;
use hail_server::config::{DiscoveryConfig, OrganisationConfig};
use hail_server::db::Migration;
use hail_server::discovery::{
    DISCOVERY_PATH, DevMode, DiscoveryState, DiscoveryTiming, FAILURE_TTL, MethodRow, MethodSource,
    PgMethodSource, PluginRegistry,
};
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use hail_server::serve::bootstrap_until;
use hail_server::store::{self, OrgScope, StoreError, auth_methods, organisations};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, PgPool};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::ServiceExt;

const SECRET: &str = "super-secret-config-value";
const ORGANISATION_LOCK: i64 = 0x6861_696c_5f6f_7267;
const WAITING_FOR_ORGANISATION_LOCK: &str =
    "wait_event_type = 'Lock' and query ilike '%pg_advisory_xact_lock%'";
const APPEAR_LIMIT: Duration = Duration::from_secs(30);
const STOP_LIMIT: Duration = Duration::from_secs(2);

struct Instance {
    child: Child,
    port: u16,
    log: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Instance {
    fn spawn(database_url: &str, extra_env: &[(&str, &str)]) -> Instance {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("server.log");
        let log = File::create(&log_path).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_hail-server"))
            .arg("serve")
            .env_clear()
            .env("HAIL_DATABASE_URL", database_url)
            .env("HAIL_SERVER_LISTEN", format!("127.0.0.1:{port}"))
            .env("HAIL_SERVER_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
            .env("HAIL_SECRETS_KEK", common::TEST_KEK)
            .env("HAIL_SERVER_DRAIN_SECS", "0")
            .envs(extra_env.iter().copied())
            .stdout(log)
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        Instance {
            child,
            port,
            log: log_path,
            _dir: dir,
        }
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn terminate(&self) {
        let signalled = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(signalled.success());
    }

    fn wait_for_exit(&mut self) -> std::process::ExitStatus {
        let deadline = Instant::now() + STOP_LIMIT;
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                return exit;
            }
            assert!(Instant::now() < deadline, "server did not exit in time");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    async fn get(&self, path: &str) -> Option<(u16, String)> {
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

    async fn wait_until_ready(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                panic!("server exited early with {exit}");
            }
            if self.get("/readyz").await.map(|reply| reply.0) == Some(200) {
                return;
            }
            assert!(Instant::now() < deadline, "server never became ready");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn method_ids(&self) -> Vec<String> {
        let (status, body) = self.get(DISCOVERY_PATH).await.unwrap();
        assert_eq!(status, 200);
        DiscoveryDocument::parse(&body)
            .unwrap()
            .methods()
            .map(|method| method.id.clone())
            .collect()
    }

    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn started(database: &TestDb) -> Instance {
    let mut instance = Instance::spawn(&database.url, &[]);
    instance.wait_until_ready().await;
    instance
}

async fn counts(pool: &PgPool) -> (i64, i64) {
    let organisations = sqlx::query_scalar("select count(*) from organisation")
        .fetch_one(pool)
        .await
        .unwrap();
    let methods = sqlx::query_scalar("select count(*) from auth_method")
        .fetch_one(pool)
        .await
        .unwrap();
    (organisations, methods)
}

fn method(id: &str, enabled: bool, position: i32) -> MethodRow {
    MethodRow {
        id: id.to_owned(),
        kind: "password".to_owned(),
        label: format!("label of {id}"),
        enabled,
        position,
        config: json!({ "bind_password": SECRET }),
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn first_start_creates_the_organisation_and_the_local_method() {
    let database = TestDb::create().await;
    let server = started(&database).await;

    let (status, body) = server.get(DISCOVERY_PATH).await.unwrap();
    assert_eq!(status, 200);
    let document = DiscoveryDocument::parse(&body).unwrap();
    let methods: Vec<_> = document.methods().collect();
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].id, "local");
    assert_eq!(methods[0].r#type.as_str(), "password");
    assert_eq!(methods[0].flow.as_str(), "challenge");

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let organisation = organisations::get(&pool, &scope).await.unwrap();
    assert_eq!(
        (organisation.name.as_str(), organisation.slug.as_str()),
        ("Hail", "default")
    );
    let stored = auth_methods::find(&pool, &scope, "local")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.label, "Hail account");
    assert!(stored.enabled);
    assert_eq!(stored.position, 0);
    assert_eq!(stored.config, json!({}));

    pool.close().await;
    server.stop();
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn organisation_name_and_slug_come_from_the_environment() {
    let database = TestDb::create().await;
    let mut server = Instance::spawn(
        &database.url,
        &[
            ("HAIL_ORGANISATION_NAME", "Acme Telecom"),
            ("HAIL_ORGANISATION_SLUG", "acme"),
        ],
    );
    server.wait_until_ready().await;

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let organisation = organisations::get(&pool, &scope).await.unwrap();
    assert_eq!(organisation.name, "Acme Telecom");
    assert_eq!(organisation.slug, "acme");

    pool.close().await;
    server.stop();
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn restart_keeps_the_existing_method_untouched() {
    let database = TestDb::create().await;
    let first = started(&database).await;
    first.stop();

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let edited = MethodRow {
        id: "local".to_owned(),
        kind: "password".to_owned(),
        label: "Staff sign-in".to_owned(),
        enabled: true,
        position: 7,
        config: json!({ "note": "edited" }),
    };
    auth_methods::update(&pool, &scope, &edited).await.unwrap();

    let second = started(&database).await;
    assert_eq!(second.method_ids().await, vec!["local"]);
    let stored = auth_methods::find(&pool, &scope, "local")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored, edited);
    assert_eq!(counts(&pool).await, (1, 1));

    pool.close().await;
    second.stop();
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn restart_keeps_a_disabled_method_disabled() {
    let database = TestDb::create().await;
    let first = started(&database).await;
    first.stop();

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let mut local = auth_methods::find(&pool, &scope, "local")
        .await
        .unwrap()
        .unwrap();
    local.enabled = false;
    auth_methods::update(&pool, &scope, &local).await.unwrap();

    let second = started(&database).await;
    assert!(second.method_ids().await.is_empty());
    let stored = auth_methods::find(&pool, &scope, "local")
        .await
        .unwrap()
        .unwrap();
    assert!(!stored.enabled);
    assert_eq!(counts(&pool).await, (1, 1));

    pool.close().await;
    second.stop();
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_replicas_started_together_create_one_organisation_and_one_method() {
    let database = TestDb::create().await;
    let mut first = Instance::spawn(&database.url, &[]);
    let mut second = Instance::spawn(&database.url, &[]);
    first.wait_until_ready().await;
    second.wait_until_ready().await;

    assert_eq!(first.method_ids().await, vec!["local"]);
    assert_eq!(second.method_ids().await, vec!["local"]);
    let pool = database.pool().await;
    assert_eq!(counts(&pool).await, (1, 1));

    pool.close().await;
    drop((first, second));
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn concurrent_bootstrap_calls_converge_on_one_organisation_and_one_method() {
    for _ in 0..5 {
        let (database, setup) = TestDb::migrated().await;
        setup.close().await;
        let pool = database.wide_pool(8).await;
        let mut runs = Vec::new();
        for _ in 0..8 {
            let pool = pool.clone();
            runs.push(tokio::spawn(async move {
                let scope = store::ensure_single_organisation(&pool, "Hail", "default").await?;
                auth_methods::ensure_default_password_method(&pool, &scope).await?;
                Ok::<_, StoreError>(scope)
            }));
        }
        let mut scopes = Vec::new();
        for run in runs {
            scopes.push(run.await.unwrap().unwrap());
        }
        assert!(scopes.windows(2).all(|pair| pair[0] == pair[1]));
        assert_eq!(counts(&pool).await, (1, 1));
        pool.close().await;
        database.drop_database().await;
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn pg_source_lists_enabled_methods_by_position_then_id() {
    let (database, pool) = TestDb::migrated().await;
    let source = PgMethodSource::new(pool.clone());
    let missing = source.list_enabled_ordered().await.unwrap_err().to_string();
    assert!(missing.contains("organisation"), "{missing}");

    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    for row in [
        method("b", true, 1),
        method("a", true, 1),
        method("z", true, 0),
        method("off", false, -5),
    ] {
        auth_methods::create(&pool, &scope, &row).await.unwrap();
    }
    let rows = source.list_enabled_ordered().await.unwrap();
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["z", "a", "b"]);
    assert_eq!(rows[0].config, json!({ "bind_password": SECRET }));

    pool.close().await;
    database.drop_database().await;
}

async fn count_waiting(pool: &PgPool) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!(
        "select count(*) from pg_stat_activity where datname = current_database() \
         and pid <> pg_backend_pid() and {WAITING_FOR_ORGANISATION_LOCK}"
    )))
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn wait_for_waiting(pool: &PgPool, expected: i64, limit: Duration) {
    let deadline = Instant::now() + limit;
    loop {
        let count = count_waiting(pool).await;
        if count == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{count} backends wait for the organisation lock, expected {expected}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn hold_organisation_lock(database: &TestDb) -> sqlx::PgConnection {
    let mut holder = database.connection().await;
    sqlx::query("select pg_advisory_lock($1)")
        .bind(ORGANISATION_LOCK)
        .execute(&mut holder)
        .await
        .unwrap();
    holder
}

fn organisation() -> OrganisationConfig {
    OrganisationConfig {
        name: "Hail".to_owned(),
        slug: "default".to_owned(),
    }
}

fn router_over(source: PgMethodSource, timing: DiscoveryTiming) -> axum::Router {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    let discovery = DiscoveryState::new(
        DiscoveryConfig::new("https://hail.example.com".parse().unwrap()),
        Arc::new(source),
        PluginRegistry::stage_one(),
        DevMode::default(),
    )
    .with_timing(timing);
    http::main_router(
        AppState {
            pool,
            metrics: Arc::new(Metrics::new().unwrap()),
            readiness: Arc::new(Readiness::new()),
            discovery,
        },
        true,
    )
}

async fn get_discovery(router: &axum::Router) -> axum::http::Response<Body> {
    router
        .clone()
        .oneshot(
            Request::builder()
                .uri(DISCOVERY_PATH)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn a_closed_pool_gives_503_without_caching() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
        .unwrap();
    pool.close().await;
    let response = get_discovery(&router_over(
        PgMethodSource::new(pool),
        DiscoveryTiming::default(),
    ))
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert!(body.is_empty());
}

#[test]
fn the_discovery_row_is_the_store_row_and_hides_its_config() {
    fn store_row(row: MethodRow) -> auth_methods::MethodRow {
        row
    }
    let shown = format!("{:?}", store_row(method("local", true, 0)));
    assert!(!shown.contains(SECRET), "{shown}");
    assert!(shown.contains("<redacted>"), "{shown}");
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sigterm_during_bootstrap_exits_quickly_and_releases_the_backend() {
    let database = TestDb::create().await;
    let holder = hold_organisation_lock(&database).await;
    let pool = database.pool().await;
    let mut server = Instance::spawn(&database.url, &[]);
    wait_for_waiting(&pool, 1, APPEAR_LIMIT).await;
    assert_eq!(server.get("/healthz").await.map(|reply| reply.0), Some(200));
    assert_eq!(server.get("/readyz").await.map(|reply| reply.0), Some(503));

    let signalled = Instant::now();
    server.terminate();
    let exit = server.wait_for_exit();
    assert!(signalled.elapsed() < STOP_LIMIT);
    assert_eq!(exit.code(), Some(0), "{}", server.log_text());
    assert!(!server.log_text().contains("serving"));
    wait_for_waiting(&pool, 0, STOP_LIMIT).await;

    drop(holder);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn bootstrap_times_out_without_a_signal_and_releases_the_backend() {
    let (database, pool) = TestDb::migrated().await;
    let holder = hold_organisation_lock(&database).await;
    let watcher = database.pool().await;

    let started = Instant::now();
    let error = bootstrap_until(
        &pool,
        &organisation(),
        Duration::from_secs(1),
        std::future::pending(),
    )
    .await
    .err()
    .expect("bootstrap must time out");
    assert_eq!(error.to_string(), "bootstrap timed out after 1s");
    assert!(started.elapsed() < Duration::from_secs(3));
    wait_for_waiting(&watcher, 0, STOP_LIMIT).await;

    drop(holder);
    pool.close().await;
    watcher.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn organisation_and_method_become_visible_together() {
    let (database, pool) = TestDb::migrated().await;
    let mut tx = pool.begin().await.unwrap();
    let (scope, created) = store::ensure_single_organisation_in(&mut tx, "Hail", "default")
        .await
        .unwrap();
    assert!(created);
    assert!(
        auth_methods::ensure_default_password_method(&mut *tx, &scope)
            .await
            .unwrap()
    );

    let mut observer = database.connection().await;
    assert!(matches!(
        OrgScope::single(&mut observer).await,
        Err(StoreError::NoOrganisation)
    ));
    tx.commit().await.unwrap();

    let seen = OrgScope::single(&mut observer).await.unwrap();
    let methods = auth_methods::list_enabled_ordered(&mut observer, &seen)
        .await
        .unwrap();
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].id, "local");

    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn discovery_recovers_from_a_missing_organisation_within_the_failure_ttl() {
    let (database, pool) = TestDb::migrated().await;
    let router = router_over(
        PgMethodSource::new(pool.clone()),
        DiscoveryTiming::default(),
    );

    let before = get_discovery(&router).await;
    assert_eq!(before.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(before.headers()[header::CACHE_CONTROL], "no-store");

    let outcome = bootstrap_until(&pool, &organisation(), STOP_LIMIT, std::future::pending())
        .await
        .unwrap();
    assert!(matches!(outcome, Migration::Done));
    tokio::time::sleep(FAILURE_TTL + Duration::from_millis(200)).await;

    let after = get_discovery(&router).await;
    assert_eq!(after.status(), StatusCode::OK);
    let body = to_bytes(after.into_body(), usize::MAX).await.unwrap();
    let document = DiscoveryDocument::parse(std::str::from_utf8(&body).unwrap()).unwrap();
    let ids: Vec<&str> = document
        .methods()
        .map(|method| method.id.as_str())
        .collect();
    assert_eq!(ids, ["local"]);

    pool.close().await;
    database.drop_database().await;
}
