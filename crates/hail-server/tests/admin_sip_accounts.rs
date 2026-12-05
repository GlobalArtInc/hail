mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use std::sync::atomic::Ordering;

use admin_sip_support::{ACCOUNTS, Admin, Captured, account_body, field_errors, path};
use admin_support::assert_problem;
use axum::http::{Method, StatusCode};
use hail_server::secrets::{PURPOSE_SIP_ACCOUNT, SecretRef, SecretStore};
use serde_json::{Value, json};
use uuid::Uuid;

const FIRST: &str = "first-Pa55word!";
const SECOND: &str = "second-Pa55word!";

async fn secret_ref(a: &Admin, account: &Value) -> Option<String> {
    let id = Uuid::parse_str(account["id"].as_str().unwrap()).unwrap();
    sqlx::query_scalar("select secret_ref from sip_account where id = $1")
        .bind(id)
        .fetch_one(&a.h.pool)
        .await
        .unwrap()
}

async fn stored_password(a: &Admin, reference: &str) -> String {
    let reference: SecretRef = reference.parse().unwrap();
    let plain =
        a.h.secrets
            .get(&a.h.scope, PURPOSE_SIP_ACCOUNT, &reference)
            .await
            .unwrap();
    String::from_utf8(plain.to_vec()).unwrap()
}

fn assert_no_secret(text: &str, reference: Option<&str>) {
    for secret in [FIRST, SECOND] {
        assert!(!text.contains(secret), "a password leaked: {text}");
    }
    if let Some(reference) = reference {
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
    let reference = secret_ref(&a, &account).await.unwrap();
    assert_eq!(stored_password(&a, &reference).await, FIRST);
    assert_eq!(a.secrets().await, 1);

    let url = path(ACCOUNTS, &account);
    let read = a.get(&url).await;
    let listed = a.get(&format!("{ACCOUNTS}?q=line")).await;
    assert_eq!(listed.body["total"], 1);
    let mut change = account_body(&server, "1001", SECOND);
    change["display_name"] = json!("Front desk");
    let etag = account["etag"].as_str().unwrap();
    let updated = a
        .call(Method::PUT, &url, Some(&change), Some(etag), None)
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.summary());
    let replaced = secret_ref(&a, &updated.body).await.unwrap();
    assert_ne!(replaced, reference);
    assert_eq!(stored_password(&a, &replaced).await, SECOND);
    assert_eq!(a.secrets().await, 1, "the replaced password is deleted");

    let mut bad = account_body(&server, "1002", SECOND);
    bad["password"] = json!(format!("{SECOND}\n"));
    let refused = a.call(Method::POST, ACCOUNTS, Some(&bad), None, None).await;
    assert_eq!(
        field_errors(&refused),
        [("password".to_owned(), "invalid".to_owned())]
    );

    let audit = a.audit().await;
    assert!(
        audit.contains(r#"{"after": "changed", "field": "password", "before": null}"#),
        "{audit}"
    );
    for text in [
        account.to_string(),
        read.raw().to_owned(),
        listed.raw().to_owned(),
        updated.raw().to_owned(),
        refused.raw().to_owned(),
        audit,
        captured.text(),
    ] {
        assert_no_secret(&text, Some(&reference));
        assert_no_secret(&text, Some(&replaced));
    }
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_without_its_account_is_deleted_in_the_same_request() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let account = a.account(&server, "1001", FIRST).await;
    let reference = secret_ref(&a, &account).await.unwrap();

    let taken = a
        .call(
            Method::POST,
            ACCOUNTS,
            Some(&account_body(&server, "1001", SECOND)),
            None,
            None,
        )
        .await;
    assert_problem(&taken, StatusCode::CONFLICT, "conflict");
    assert_eq!(
        field_errors(&taken),
        [("user".to_owned(), "taken".to_owned())]
    );
    let mut nowhere = account_body(&server, "1002", SECOND);
    nowhere["sip_server_id"] = json!(Uuid::now_v7().to_string());
    let reply = a
        .call(Method::POST, ACCOUNTS, Some(&nowhere), None, None)
        .await;
    assert_eq!(
        field_errors(&reply),
        [("sip_server_id".to_owned(), "invalid".to_owned())]
    );
    assert_eq!(a.secrets().await, 1);

    let url = path(ACCOUNTS, &account);
    let change = account_body(&server, "1001", SECOND);
    let stale = a
        .call(Method::PUT, &url, Some(&change), Some("\"old\""), None)
        .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    assert_eq!(a.secrets().await, 1);
    assert_eq!(secret_ref(&a, &account).await.unwrap(), reference);
    assert_eq!(stored_password(&a, &reference).await, FIRST);

    a.faulty.fail_put.store(true, Ordering::SeqCst);
    let reply = a
        .call(
            Method::POST,
            ACCOUNTS,
            Some(&account_body(&server, "1003", SECOND)),
            None,
            None,
        )
        .await;
    assert_problem(&reply, StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    a.faulty.fail_put.store(false, Ordering::SeqCst);
    assert_eq!(a.count("select count(*) from sip_account").await, 1);

    a.faulty.fail_delete.store(true, Ordering::SeqCst);
    let reply = a
        .call(
            Method::POST,
            ACCOUNTS,
            Some(&account_body(&server, "1001", SECOND)),
            None,
            None,
        )
        .await;
    assert_problem(&reply, StatusCode::CONFLICT, "conflict");
    assert_eq!(
        a.secrets().await,
        2,
        "a failed compensation leaves the password behind"
    );
    assert_eq!(a.count("select count(*) from sip_account").await, 1);
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn deleting_an_account_deletes_its_password_and_assignments() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let account = a.account(&server, "1001", FIRST).await;
    let ada: String = sqlx::query_scalar("select id::text from app_user limit 1")
        .fetch_one(&a.h.pool)
        .await
        .unwrap();
    let url = path(ACCOUNTS, &account);
    let assigned = a
        .call(
            Method::POST,
            &format!("{url}/assignments"),
            Some(&json!({"assignee": {"type": "user", "id": ada}})),
            account["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(
        assigned.status,
        StatusCode::CREATED,
        "{}",
        assigned.summary()
    );
    let current = a.get(&url).await.body;
    let reply = a
        .call(Method::DELETE, &url, None, account["etag"].as_str(), None)
        .await;
    assert_problem(
        &reply,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let reply = a
        .call(Method::DELETE, &url, None, current["etag"].as_str(), None)
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    assert_eq!(a.secrets().await, 0);
    assert_eq!(a.count("select count(*) from assignment").await, 0);
    assert_eq!(a.get(&url).await.status, StatusCode::NOT_FOUND);
    assert!(a.audit().await.contains("account.deleted"));
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_the_static_mode_and_valid_fields_are_accepted() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let cases = [
        (
            json!({"credential_mode": "edge"}),
            "credential_mode",
            "invalid",
        ),
        (
            json!({"credential_mode": "ephemeral"}),
            "credential_mode",
            "invalid",
        ),
        (json!({"user": "ana@pbx"}), "user", "invalid"),
        (json!({"user": "a".repeat(65)}), "user", "too_long"),
        (json!({"password": ""}), "password", "required"),
        (
            json!({"password": "x".repeat(1025)}),
            "password",
            "too_long",
        ),
        (json!({"auth_user": " "}), "auth_user", "required"),
        (json!({"sip_server_id": "1"}), "sip_server_id", "invalid"),
        (json!({"secret_ref": "x"}), "secret_ref", "unknown"),
    ];
    for (change, field, code) in cases {
        let mut body = account_body(&server, "1001", FIRST);
        for (name, value) in change.as_object().unwrap() {
            body[name] = value.clone();
        }
        let reply = a
            .call(Method::POST, ACCOUNTS, Some(&body), None, None)
            .await;
        assert_problem(
            &reply,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        );
        assert_eq!(
            field_errors(&reply),
            [(field.to_owned(), code.to_owned())],
            "{change}"
        );
    }
    let accepted = a.account(&server, &"a".repeat(64), &"x".repeat(1024)).await;
    let mut edge = account_body(&server, &"a".repeat(64), FIRST);
    edge["credential_mode"] = json!("edge");
    edge.as_object_mut().unwrap().remove("password");
    let reply = a
        .call(
            Method::PUT,
            &path(ACCOUNTS, &accepted),
            Some(&edge),
            accepted["etag"].as_str(),
            None,
        )
        .await;
    assert_eq!(
        field_errors(&reply),
        [("credential_mode".to_owned(), "invalid".to_owned())]
    );
    assert_eq!(a.secrets().await, 1);
    a.finish().await;
}
