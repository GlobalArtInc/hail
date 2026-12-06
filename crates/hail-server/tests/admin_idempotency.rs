mod admin_sip_support;
mod admin_support;
mod common;
mod tokens_support;

use admin_sip_support::{ACCOUNTS, Admin, SERVERS, path, server_body};
use admin_support::{assert_problem, sign_in};
use axum::http::{Method, StatusCode};
use serde_json::json;
use uuid::Uuid;

const KEY: &str = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7e";

async fn count(a: &Admin, sql: &'static str, id: &str) -> i64 {
    sqlx::query_scalar(sql)
        .bind(Uuid::parse_str(id).unwrap())
        .fetch_one(&a.h.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn one_key_and_body_on_another_route_is_a_conflict_not_a_replay() {
    let a = Admin::new().await;
    let server = a.server("Main", "pbx.own.test").await;
    let first = a.account(&server, "1001", "secret-1").await;
    let second = a.account(&server, "1002", "secret-2").await;
    let user = a.h.user("bob@own.test").await.to_string();
    let body = json!({"assignee": {"type": "user", "id": user}});

    let created = a
        .call(
            Method::POST,
            &format!("{}/assignments", path(ACCOUNTS, &first)),
            Some(&body),
            first["etag"].as_str(),
            Some(KEY),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.summary());
    let elsewhere = a
        .call(
            Method::POST,
            &format!("{}/assignments", path(ACCOUNTS, &second)),
            Some(&body),
            second["etag"].as_str(),
            Some(KEY),
        )
        .await;
    assert_problem(&elsewhere, StatusCode::CONFLICT, "idempotency_conflict");
    let assigned = "select count(*) from assignment where account_id = $1";
    assert_eq!(count(&a, assigned, second["id"].as_str().unwrap()).await, 0);
    a.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn one_key_from_another_console_session_creates_on_its_own() {
    let mut a = Admin::new().await;
    let created = a
        .call(
            Method::POST,
            SERVERS,
            Some(&server_body("Main", "pbx.own.test")),
            None,
            Some(KEY),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.summary());

    let ada: Uuid = sqlx::query_scalar("select id from app_user where email = 'ada@own.test'")
        .fetch_one(&a.h.pool)
        .await
        .unwrap();
    let first = std::mem::replace(&mut a.console, sign_in(&a.h, ada).await);
    let other = a
        .call(
            Method::POST,
            SERVERS,
            Some(&server_body("Backup", "pbx2.own.test")),
            None,
            Some(KEY),
        )
        .await;
    assert_eq!(other.status, StatusCode::CREATED, "{}", other.summary());
    assert!(other.headers.get("idempotency-replayed").is_none());
    assert_ne!(other.body["id"], created.body["id"]);

    a.console = first;
    let replay = a
        .call(
            Method::POST,
            SERVERS,
            Some(&server_body("Main", "pbx.own.test")),
            None,
            Some(KEY),
        )
        .await;
    assert_eq!(replay.status, StatusCode::CREATED, "{}", replay.summary());
    assert_eq!(replay.headers["idempotency-replayed"], "true");
    assert_eq!(replay.body["id"], created.body["id"]);
    a.finish().await;
}
