mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use std::sync::atomic::Ordering;

use admin_sip_support::{ACCOUNTS, Admin, Captured, account_body, field_errors, path};
use admin_support::assert_problem;
use axum::http::{Method, StatusCode};
use serde_json::json;

const FIRST: &str = "first-Pa55word!";
const SECOND: &str = "second-Pa55word!";
const THIRD: &str = "third-Pa55word!";

fn assert_no_secret(text: &str, references: &[&str]) {
    for secret in [FIRST, SECOND, THIRD] {
        assert!(!text.contains(secret), "a password leaked: {text}");
    }
    for reference in references {
        assert!(
            !text.contains(reference),
            "a secret reference leaked: {text}"
        );
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_password_is_written_but_never_returned_logged_or_audited() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let account = a.account(&server, "1001", FIRST).await;
    assert_eq!(account["aor"], "sip:1001@pbx.own.test");
    assert_eq!(account["user"], "1001");
    assert_eq!(account["credential_mode"], "static");
    assert_eq!(account["password"]["set"], true);
    assert!(account["password"]["changed_at"].is_string());
    let reference = a.secret_ref(&account).await.unwrap();
    assert_eq!(a.stored_password(&reference).await, FIRST);
    assert_eq!(a.secrets().await, 1);

    let url = path(ACCOUNTS, &account);
    let read = a.get(&url).await;
    let listed = a.get(&format!("{ACCOUNTS}?q=1001")).await;
    assert_eq!(listed.body["total"], 1);
    let mut change = account_body(&server, "1001", SECOND);
    change["display_name"] = json!("Front desk");
    let etag = account["etag"].as_str().unwrap();
    let updated = a
        .call(Method::PUT, &url, Some(&change), Some(etag), None)
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.summary());
    let replaced = a.secret_ref(&updated.body).await.unwrap();
    assert_ne!(replaced, reference);
    assert_eq!(a.stored_password(&replaced).await, SECOND);
    assert_eq!(a.secrets().await, 1, "the replaced password is deleted");

    let mut bad = account_body(&server, "1002", SECOND);
    bad["password"] = json!(format!("{SECOND}\n"));
    let refused = a.call(Method::POST, ACCOUNTS, Some(&bad), None, None).await;
    assert_eq!(
        field_errors(&refused),
        [("password".to_owned(), "invalid".to_owned())]
    );

    a.faulty.fail_put.store(true, Ordering::SeqCst);
    let failed = a
        .call(
            Method::POST,
            ACCOUNTS,
            Some(&account_body(&server, "1003", THIRD)),
            None,
            None,
        )
        .await;
    a.faulty.fail_put.store(false, Ordering::SeqCst);
    assert_problem(&failed, StatusCode::INTERNAL_SERVER_ERROR, "internal_error");

    let audit = a.audit().await;
    assert!(
        audit.contains(r#"{"after": "changed", "field": "password", "before": null}"#),
        "{audit}"
    );
    let logs = captured.text();
    assert!(
        logs.contains("the secret store failed during an admin change"),
        "the log capture saw no admin event: {logs}"
    );
    for text in [
        account.to_string(),
        read.raw().to_owned(),
        listed.raw().to_owned(),
        updated.raw().to_owned(),
        refused.raw().to_owned(),
        failed.raw().to_owned(),
        audit,
        logs,
    ] {
        assert_no_secret(&text, &[&reference, &replaced]);
    }
    a.finish().await;
}
