mod common;
mod server_support;

use std::os::unix::fs::PermissionsExt;

use common::TestDb;
use hail_server::bootstrap::ONE_TIME_PASSWORD_CHARS;
use hail_server::store::admin_roles::{self, AdminRole};
use hail_server::store::{OrgScope, users};
use server_support::{
    admin_init, count, lock_app_user, organisation_lock_holders_waiting_on_app_user, text,
    verifies, wait_for_count,
};
use sqlx::PgPool;

const USERS: &str = "select count(*) from app_user";
const CREATED: &str = "select count(*) from audit_event where action = 'user.created'";
const SHARED_FILE: &str = "readable by group or others";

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
