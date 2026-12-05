mod common;
mod server_support;

use common::TestDb;
use hail_server::store::{OrgScope, users};
use server_support::{admin_init, admin_reset, count, text, verifies};

const RESETS: &str = "select count(*) from audit_event where action = 'password_reset' \
                      and actor = 'system' and details->>'policy_checked' = 'true'";

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn reset_password_refuses_an_unknown_account_and_a_password_breaking_the_policy() {
    let database = TestDb::create().await;
    assert!(
        admin_init(&database.url, &["--email", "ada@example.com"])
            .status
            .success()
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("password");
    let path = file.to_str().unwrap();

    let unknown = admin_reset(&database.url, &["--email", "bob@example.com"]);
    assert!(!unknown.status.success());
    assert!(
        text(&unknown.stderr).contains("no account signs in as \"bob@example.com\""),
        "{}",
        text(&unknown.stderr)
    );
    assert!(!text(&unknown.stdout).contains("one-time password"));

    std::fs::write(&file, "elevenchars\n").unwrap();
    let short = admin_reset(
        &database.url,
        &["--email", "ada@example.com", "--password-file", path],
    );
    assert!(!short.status.success());
    assert!(
        text(&short.stderr).contains("too_short"),
        "{}",
        text(&short.stderr)
    );
    assert!(!text(&short.stderr).contains("elevenchars"));

    let chosen = "a long enough password";
    std::fs::write(&file, format!("{chosen}\n")).unwrap();
    let output = admin_reset(
        &database.url,
        &["--email", "Ada@Example.com", "--password-file", path],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(!text(&output.stdout).contains(chosen));
    assert!(!text(&output.stdout).contains("one-time password"));

    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let user = users::find_by_email(&pool, &scope, "ada@example.com")
        .await
        .unwrap()
        .unwrap();
    assert!(user.must_change_password);
    assert!(verifies(&pool, user.id, chosen).await);
    assert_eq!(count(&pool, RESETS).await, 1);
    pool.close().await;
    database.drop_database().await;
}
