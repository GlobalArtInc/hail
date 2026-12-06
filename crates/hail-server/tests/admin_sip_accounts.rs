mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use admin_sip_support::{ACCOUNTS, Admin, account_body, field_errors, path};
use admin_support::assert_problem;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

const FIRST: &str = "first-Pa55word!";
const SECOND: &str = "second-Pa55word!";

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_without_its_account_is_deleted_in_the_same_request() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let account = a.account(&server, "1001", FIRST).await;
    let reference = a.secret_ref(&account).await.unwrap();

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
    a.faulty.fail_put.store(true, Ordering::SeqCst);
    let stale = a
        .call(Method::PUT, &url, Some(&change), Some("\"old\""), None)
        .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let missing = format!("{ACCOUNTS}/{}", Uuid::now_v7());
    let gone = a
        .call(
            Method::PUT,
            &missing,
            Some(&change),
            account["etag"].as_str(),
            None,
        )
        .await;
    assert_problem(&gone, StatusCode::NOT_FOUND, "not_found");
    assert_eq!(a.secrets().await, 1);
    assert_eq!(a.secret_ref(&account).await.unwrap(), reference);
    assert_eq!(a.stored_password(&reference).await, FIRST);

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
    let details: Vec<Value> = sqlx::query_scalar(
        "select details from audit_event where action like 'account.%' or action like 'assignment.%'",
    )
    .fetch_all(&a.h.pool)
    .await
    .unwrap();
    assert_eq!(details.len(), 3);
    let mut requests: Vec<Uuid> = details
        .iter()
        .map(|details| {
            assert_eq!(details["client_address"], "203.0.113.7");
            Uuid::parse_str(details["request_id"].as_str().unwrap()).unwrap()
        })
        .collect();
    requests.sort();
    requests.dedup();
    assert_eq!(requests.len(), 3, "every change carries its own request id");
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

async fn line(a: &Admin, server: &Value, user: &str, auth_user: &str, name: &str) -> Value {
    let mut body = account_body(server, user, FIRST);
    body["auth_user"] = json!(auth_user);
    body["display_name"] = json!(name);
    a.create(ACCOUNTS, &body).await
}

fn users(reply: &Value) -> Vec<String> {
    reply["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["user"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn accounts_are_paged_by_name_and_filtered_by_server_and_text() {
    let a = Admin::new().await;
    let one = a.server("One", "pbx.one.test").await;
    let two = a.server("Two", "pbx.two.test").await;
    let mut desks = [
        line(&a, &one, "1001", "alpha", "Desk").await,
        line(&a, &one, "1002", "1002", "Desk").await,
    ];
    line(&a, &two, "1003", "1003", "Lobby").await;
    line(&a, &two, "1004", "1004", "Front").await;
    desks.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    let mut expected: Vec<String> = desks
        .iter()
        .map(|desk| desk["user"].as_str().unwrap().to_owned())
        .collect();
    expected.extend(["1004".to_owned(), "1003".to_owned()]);

    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..4 {
        let url = match cursor.as_deref() {
            Some(cursor) => format!("{ACCOUNTS}?limit=1&cursor={cursor}"),
            None => format!("{ACCOUNTS}?limit=1"),
        };
        let page = a.get(&url).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.summary());
        assert_eq!(page.body["total"], 4);
        seen.extend(users(&page.body));
        cursor = page.body["next_cursor"].as_str().map(str::to_owned);
    }
    assert_eq!(seen, expected);
    assert_eq!(cursor, None);

    let two_id = two["id"].as_str().unwrap();
    for (query, total, expected) in [
        (format!("sip_server_id={two_id}"), 2, vec!["1004", "1003"]),
        ("q=ALPHA".to_owned(), 1, vec!["1001"]),
        ("q=lobby".to_owned(), 1, vec!["1003"]),
        ("q=pbx.two".to_owned(), 2, vec!["1004", "1003"]),
        (
            format!("q=pbx.two&sip_server_id={}", one["id"].as_str().unwrap()),
            0,
            Vec::new(),
        ),
    ] {
        let page = a.get(&format!("{ACCOUNTS}?{query}")).await;
        assert_eq!(page.body["total"], total, "{query}");
        assert_eq!(users(&page.body), expected, "{query}");
    }
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_change_to_a_taken_user_is_refused_and_keeps_both_passwords() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    a.account(&server, "1001", FIRST).await;
    let second = a.account(&server, "1002", FIRST).await;
    let reference = a.secret_ref(&second).await.unwrap();
    let reply = a
        .call(
            Method::PUT,
            &path(ACCOUNTS, &second),
            Some(&account_body(&server, "1001", SECOND)),
            second["etag"].as_str(),
            None,
        )
        .await;
    assert_problem(&reply, StatusCode::CONFLICT, "conflict");
    assert_eq!(
        field_errors(&reply),
        [("user".to_owned(), "taken".to_owned())]
    );
    assert_eq!(a.secrets().await, 2);
    assert_eq!(a.secret_ref(&second).await.unwrap(), reference);
    assert_eq!(a.stored_password(&reference).await, FIRST);
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_secret_store_that_does_not_answer_does_not_hold_the_request() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let patience = Duration::from_secs(30);
    a.faulty.hang_put.store(true, Ordering::SeqCst);
    let body = account_body(&server, "1001", FIRST);
    let stalled = timeout(
        patience,
        a.call(Method::POST, ACCOUNTS, Some(&body), None, None),
    )
    .await
    .expect("a stalled password write held the request");
    a.faulty.hang_put.store(false, Ordering::SeqCst);
    assert_problem(
        &stalled,
        StatusCode::SERVICE_UNAVAILABLE,
        "service_unavailable",
    );
    assert_eq!(a.count("select count(*) from sip_account").await, 0);

    let account = a.account(&server, "1001", FIRST).await;
    a.faulty.hang_put.store(true, Ordering::SeqCst);
    let change = account_body(&server, "1001", SECOND);
    let stalled = timeout(
        patience,
        a.call(
            Method::PUT,
            &path(ACCOUNTS, &account),
            Some(&change),
            account["etag"].as_str(),
            None,
        ),
    )
    .await
    .expect("a stalled password change held the request");
    a.faulty.hang_put.store(false, Ordering::SeqCst);
    assert_problem(
        &stalled,
        StatusCode::SERVICE_UNAVAILABLE,
        "service_unavailable",
    );
    let reference = a.secret_ref(&account).await.unwrap();
    assert_eq!(a.stored_password(&reference).await, FIRST);
    a.faulty.hang_delete.store(true, Ordering::SeqCst);
    let removed = timeout(
        patience,
        a.call(
            Method::DELETE,
            &path(ACCOUNTS, &account),
            None,
            account["etag"].as_str(),
            None,
        ),
    )
    .await
    .expect("a stalled password delete held the request");
    assert_eq!(
        removed.status,
        StatusCode::NO_CONTENT,
        "{}",
        removed.summary()
    );
    assert_eq!(a.count("select count(*) from sip_account").await, 0);
    a.finish().await;
}
