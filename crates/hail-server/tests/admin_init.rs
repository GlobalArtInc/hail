mod common;
mod server_support;

use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use common::TestDb;
use hail_server::bootstrap::ONE_TIME_PASSWORD_CHARS;
use hail_server::db;
use hail_server::store::admin_roles::{self, AdminRole};
use hail_server::store::{OrgScope, users};
use server_support::{
    admin_init, command, count, lock_app_user, organisation_lock_holders_waiting_on_app_user, text,
    verifies, wait_for_count,
};
use sqlx::migrate::Migrator;
use sqlx::{Connection, PgConnection, PgPool};

const USERS: &str = "select count(*) from app_user";
const CREATED: &str = "select count(*) from audit_event where action = 'user.created'";
const SHARED_FILE: &str = "readable by group or others";
const STOP_LIMIT: Duration = Duration::from_secs(5);
const COMMIT_LOCK: i64 = 7;
const HOLD_COMMIT: &str = "create function hold_commit() returns trigger language plpgsql as \
     $$ begin perform pg_advisory_xact_lock(7); return null; end $$; \
     create constraint trigger hold_commit after insert on app_user \
     deferrable initially deferred for each row execute function hold_commit();";
const COMMIT_WAITERS: &str = "select count(*) from pg_locks where locktype = 'advisory' \
     and objid = 7 and not granted \
     and database = (select oid from pg_database where datname = current_database())";
const IGNORE_CANCEL: &str = "create sequence ignored_cancels; \
     create function ignore_cancel() returns trigger language plpgsql as \
     $$ begin loop begin perform pg_advisory_xact_lock(7); return null; \
     exception when query_canceled then perform nextval('ignored_cancels'); end; end loop; end $$; \
     create trigger ignore_cancel after insert on app_user \
     for each row execute function ignore_cancel();";
const IGNORED_CANCELS: &str =
    "select case when is_called then last_value else 0 end from ignored_cancels";
const MIGRATION_SLEEPERS: &str = "select count(*) from pg_stat_activity \
     where datname = current_database() and wait_event = 'PgSleep'";
const MIGRATION_WAITERS: &str = "select count(*) from pg_stat_activity \
     where datname = current_database() and wait_event_type = 'Lock' \
     and query ilike '%pg_advisory_lock%'";

async fn audit_text(pool: &PgPool) -> String {
    let rows: Vec<String> = sqlx::query_scalar(
        "select concat_ws(' ', actor, action, target, details::text) from audit_event",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    rows.join("\n")
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn init_creates_one_admin_with_a_one_time_password_shown_once() {
    let database = TestDb::create().await;
    let output = admin_init(&database.url, &["--email", "Ada@Example.com"]);
    let stdout = text(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", text(&output.stderr));
    let password = stdout
        .lines()
        .find_map(|line| line.strip_prefix("one-time password: "))
        .unwrap()
        .to_owned();
    assert_eq!(password.len(), ONE_TIME_PASSWORD_CHARS);
    assert_eq!(stdout.matches(password.as_str()).count(), 1, "{stdout}");
    assert!(!text(&output.stderr).contains(&password));

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let user = users::find_by_email(&pool, &scope, "ada@example.com")
        .await
        .unwrap()
        .unwrap();
    assert!(user.must_change_password);
    assert!(!user.dev_seeded);
    assert_eq!(
        admin_roles::roles_of(&pool, &scope, user.id).await.unwrap(),
        vec![AdminRole::Admin]
    );
    assert!(verifies(&pool, user.id, &password).await);
    let audit = audit_text(&pool).await;
    assert!(audit.contains("system user.created"), "{audit}");
    assert!(!audit.contains(&password), "{audit}");
    assert_eq!(count(&pool, USERS).await, 1);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_second_init_refuses_and_changes_nothing() {
    let database = TestDb::create().await;
    assert!(
        admin_init(&database.url, &["--email", "ada@example.com"])
            .status
            .success()
    );
    let second = admin_init(&database.url, &["--email", "bob@example.com"]);
    assert!(!second.status.success());
    assert!(
        text(&second.stderr).contains("already has an account"),
        "{}",
        text(&second.stderr)
    );
    assert!(!text(&second.stdout).contains("one-time password"));
    let pool = database.pool().await;
    assert_eq!(count(&pool, USERS).await, 1);
    assert_eq!(count(&pool, CREATED).await, 1);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn inits_started_together_create_exactly_one_admin() {
    let database = TestDb::create().await;
    let runs: Vec<_> = ["ada@example.com", "bob@example.com", "eve@example.com"]
        .into_iter()
        .map(|email| {
            let url = database.url.clone();
            std::thread::spawn(move || admin_init(&url, &["--email", email]))
        })
        .collect();
    let (succeeded, failed): (Vec<_>, Vec<_>) = runs
        .into_iter()
        .map(|run| run.join().unwrap())
        .partition(|output| output.status.success());
    assert_eq!(succeeded.len(), 1);
    for output in failed {
        let stderr = text(&output.stderr);
        assert!(stderr.contains("already has an account"), "{stderr}");
    }
    let pool = database.pool().await;
    assert_eq!(count(&pool, USERS).await, 1);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn init_checks_for_accounts_while_holding_the_organisation_lock() {
    let (database, pool) = TestDb::migrated().await;
    let mut holder = lock_app_user(&database.url).await;
    let url = database.url.clone();
    let run = std::thread::spawn(move || admin_init(&url, &["--email", "ada@example.com"]));
    wait_for_count(&pool, &organisation_lock_holders_waiting_on_app_user(), 1).await;
    let users: i64 = sqlx::query_scalar(USERS)
        .fetch_one(&mut holder)
        .await
        .unwrap();
    assert_eq!(users, 0);
    drop(holder);
    let output = run.join().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(count(&pool, USERS).await, 1);
    pool.close().await;
    database.drop_database().await;
}

fn spawn_init(database_url: &str) -> Child {
    command(database_url)
        .args(["admin", "init", "--email", "ada@example.com"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn send(init: &Child, signal: &str) {
    let sent = Command::new("kill")
        .args([signal, &init.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
}

async fn interrupt(mut init: Child, signal: &str) -> (Option<ExitStatus>, Output) {
    send(&init, signal);
    let deadline = Instant::now() + STOP_LIMIT;
    let mut exit = None;
    while exit.is_none() && Instant::now() < deadline {
        exit = init.try_wait().unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if exit.is_none() {
        init.kill().unwrap();
    }
    (exit, init.wait_with_output().unwrap())
}

async fn hold_lock_seven(database_url: &str) -> PgConnection {
    let mut holder = PgConnection::connect(database_url).await.unwrap();
    sqlx::query("select pg_advisory_lock($1)")
        .bind(COMMIT_LOCK)
        .execute(&mut holder)
        .await
        .unwrap();
    holder
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_signal_while_init_waits_for_the_migration_lock_stops_it() {
    let database = TestDb::create().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("0001_block.sql"), "select pg_sleep(60);").unwrap();
    let blocker = Migrator::new(dir.path()).await.unwrap();
    let mut holder = PgConnection::connect(&database.url).await.unwrap();
    let pool = database.pool().await;
    let blocking = db::migrate(&mut holder, &blocker);
    tokio::pin!(blocking);
    tokio::select! {
        result = &mut blocking => panic!("the blocking migration finished: {result:?}"),
        () = async {
            wait_for_count(&pool, MIGRATION_SLEEPERS, 1).await;
            let init = spawn_init(&database.url);
            wait_for_count(&pool, MIGRATION_WAITERS, 1).await;
            let (exit, output) = interrupt(init, "-TERM").await;
            let stderr = text(&output.stderr);
            assert!(exit.is_some_and(|exit| !exit.success()), "{stderr}");
            assert!(stderr.contains("before migrations finished"), "{stderr}");
            assert!(!text(&output.stdout).contains("one-time password"));
            wait_for_count(&pool, MIGRATION_WAITERS, 0).await;
        } => {}
    }
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_second_signal_stops_init_when_the_database_ignores_the_cancel() {
    let (database, pool) = TestDb::migrated().await;
    sqlx::raw_sql(IGNORE_CANCEL).execute(&pool).await.unwrap();
    let holder = hold_lock_seven(&database.url).await;
    let init = spawn_init(&database.url);
    wait_for_count(&pool, COMMIT_WAITERS, 1).await;
    send(&init, "-TERM");
    wait_for_count(&pool, IGNORED_CANCELS, 1).await;
    let (exit, output) = interrupt(init, "-TERM").await;
    let stderr = text(&output.stderr);
    assert!(exit.is_some_and(|exit| !exit.success()), "{stderr}");
    assert!(stderr.contains("nothing was created"), "{stderr}");
    let stdout = text(&output.stdout);
    assert!(stdout.contains("second signal"), "{stdout}");
    assert!(!stdout.contains("one-time password"), "{stdout}");
    holder.close().await.unwrap();
    wait_for_count(&pool, COMMIT_WAITERS, 0).await;
    assert_eq!(count(&pool, USERS).await, 0);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_signal_while_init_waits_for_the_lock_stops_it_quickly_and_creates_nothing() {
    let (database, pool) = TestDb::migrated().await;
    let waiting = organisation_lock_holders_waiting_on_app_user();
    let holder = lock_app_user(&database.url).await;
    for signal in ["-TERM", "-INT"] {
        let init = spawn_init(&database.url);
        wait_for_count(&pool, &waiting, 1).await;
        let (exit, output) = interrupt(init, signal).await;
        let stderr = text(&output.stderr);
        assert!(
            exit.is_some_and(|exit| !exit.success()),
            "{signal}: {stderr}"
        );
        assert!(stderr.contains("nothing was created"), "{signal}: {stderr}");
        assert!(!text(&output.stdout).contains("one-time password"));
        wait_for_count(&pool, &waiting, 0).await;
    }
    drop(holder);
    assert_eq!(count(&pool, USERS).await, 0);
    assert_eq!(count(&pool, CREATED).await, 0);
    let output = admin_init(&database.url, &["--email", "ada@example.com"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(count(&pool, USERS).await, 1);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_signal_during_the_commit_warns_that_the_printed_password_may_be_void() {
    let (database, pool) = TestDb::migrated().await;
    sqlx::raw_sql(HOLD_COMMIT).execute(&pool).await.unwrap();
    let holder = hold_lock_seven(&database.url).await;
    let init = spawn_init(&database.url);
    wait_for_count(&pool, COMMIT_WAITERS, 1).await;
    let (exit, output) = interrupt(init, "-TERM").await;
    let stderr = text(&output.stderr);
    assert!(exit.is_some_and(|exit| !exit.success()), "{stderr}");
    assert!(stderr.contains("may or may not exist"), "{stderr}");
    let stdout = text(&output.stdout);
    let password = stdout
        .lines()
        .find_map(|line| line.strip_prefix("one-time password: "))
        .unwrap();
    assert_eq!(stdout.matches(password).count(), 1, "{stdout}");
    assert!(!stderr.contains(password), "{stderr}");
    wait_for_count(&pool, COMMIT_WAITERS, 0).await;
    holder.close().await.unwrap();
    assert_eq!(count(&pool, USERS).await, 0);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_file_must_meet_the_policy_and_is_never_printed() {
    let database = TestDb::create().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("password");
    let path = file.to_str().unwrap();

    std::fs::write(&file, "elevenchars\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    let short = admin_init(
        &database.url,
        &["--email", "ada@example.com", "--password-file", path],
    );
    assert!(!short.status.success());
    assert!(text(&short.stderr).contains("too_short"));
    let shown = format!("{}{}", text(&short.stdout), text(&short.stderr));
    assert!(!shown.contains("elevenchars"), "{shown}");
    assert!(
        shown.contains(SHARED_FILE) && shown.contains(path) && shown.contains("640"),
        "{shown}"
    );

    let chosen = "twelve chars";
    std::fs::write(&file, format!("{chosen}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let output = admin_init(
        &database.url,
        &["--email", "ada@example.com", "--password-file", path],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(!text(&output.stdout).contains(chosen));
    assert!(!text(&output.stdout).contains("one-time password"));
    assert!(!text(&output.stdout).contains(SHARED_FILE));

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let user = users::find_by_email(&pool, &scope, "ada@example.com")
        .await
        .unwrap()
        .unwrap();
    assert!(user.must_change_password);
    assert!(verifies(&pool, user.id, chosen).await);
    assert!(!audit_text(&pool).await.contains(chosen));
    pool.close().await;
    database.drop_database().await;
}
