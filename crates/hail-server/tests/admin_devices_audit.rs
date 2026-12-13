mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use std::time::Duration as StdDuration;

use admin_crud_support::{Crud, assert_problem, etag};
use axum::http::StatusCode;
use hail_server::admin;
use serde_json::{Value, json};
use signin_support::{PASSWORD, code_of};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

async fn device_status(crud: &Crud, id: &str) -> String {
    sqlx::query_scalar("select status from device where id = $1::uuid")
        .bind(id)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_revoked_device_is_signed_out_and_never_comes_back() {
    let crud = Crud::new().await;
    crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let app = crud.h.sign_in("bob@own.test", PASSWORD).await;
    let device = app.device_id.clone().unwrap();
    let listed = crud.get("/devices?q=bob").await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.summary());
    assert_eq!(listed.body["total"], 1);
    assert_eq!(listed.body["items"][0]["user"]["email"], "bob@own.test");
    assert_eq!(listed.body["items"][0]["status"], "active");
    assert!(listed.body["items"][0].get("push_handle").is_none());

    let revoked = crud.post(&format!("/devices/{device}/revoke"), None).await;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.summary());
    assert_eq!(revoked.body["status"], "revoked");
    assert_eq!(revoked.body["revoked_by"]["email"], "ada@own.test");
    etag(&revoked);
    let live: i64 = sqlx::query_scalar(
        "select count(*) from session where device_id = $1::uuid and revoked_at is null",
    )
    .bind(&device)
    .fetch_one(&crud.h.pool)
    .await
    .unwrap();
    assert_eq!(live, 0);
    let refreshed = crud.h.refresh(&app.refresh).await;
    assert_eq!(
        refreshed.status,
        StatusCode::BAD_REQUEST,
        "{}",
        refreshed.summary()
    );
    let again = crud.post(&format!("/devices/{device}/revoke"), None).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(crud.audit_count("device.revoked").await, 1);

    let started = crud.h.start_with("hail-desktop", Some(&device)).await;
    let reply = crud
        .h
        .credentials(&started.session, "bob@own.test", PASSWORD)
        .await;
    let exchanged = crud.h.exchange(&code_of(&reply), &started.verifier).await;
    assert_eq!(exchanged.status, StatusCode::OK, "{}", exchanged.summary());
    assert_ne!(exchanged.body["device_id"].as_str(), Some(device.as_str()));
    assert_eq!(device_status(&crud, &device).await, "revoked");
    let active = crud.get("/devices?status=active").await;
    assert_eq!(active.body["total"], 1);
    let revoked_only = crud.get("/devices?status=revoked&platform=macos").await;
    assert_eq!(revoked_only.body["total"], 1, "{}", revoked_only.summary());
    assert_problem(
        &crud
            .post(&format!("/devices/{}/revoke", Uuid::now_v7()), None)
            .await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    crud.finish().await;
}

async fn insert_event(crud: &Crud, at: OffsetDateTime, actor: &str, action: &str, details: Value) {
    sqlx::query(
        "insert into audit_event (id, org_id, at, actor, action, target, details) \
         values ($1, $2, $3, $4, $5, 'user:x', $6)",
    )
    .bind(Uuid::now_v7())
    .bind(crud.h.scope.org_id())
    .bind(at)
    .bind(actor)
    .bind(action)
    .bind(details)
    .execute(&crud.h.pool)
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_audit_log_pages_newest_first_and_filters_without_secrets() {
    let crud = Crud::new().await;
    let now = OffsetDateTime::now_utc();
    let ada = format!("user:{}", crud.admin);
    let base: i64 = sqlx::query_scalar("select count(*) from audit_event")
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    insert_event(
        &crud,
        now - Duration::days(4),
        &ada,
        "sign_in_failed",
        json!({"username_key": "k", "client_address": "198.51.100.7"}),
    )
    .await;
    insert_event(
        &crud,
        now - Duration::days(3),
        "system",
        "dev_mode_enabled",
        json!({}),
    )
    .await;
    insert_event(&crud, now - Duration::days(2), &ada, "group.created", json!({"request_id": "r-1", "diff": [{"field": "name", "before": null, "after": "Sales"}], "params": {"group": "Sales", "count": 2}})).await;

    let first = crud.get(&format!("/audit?limit={}", base + 1)).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.summary());
    assert_eq!(first.body["total"], Value::Null);
    let items = first.body["items"].as_array().unwrap();
    let created = items.last().unwrap().clone();
    assert_eq!(created["action"], "group.created");
    let cursor = first.body["next_cursor"].as_str().unwrap().to_owned();
    insert_event(&crud, now, &ada, "group.deleted", json!({})).await;
    let second = crud.get(&format!("/audit?limit=2&cursor={cursor}")).await;
    let actions: Vec<&str> = second.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["dev_mode_enabled", "auth.sign_in_failed"]);

    assert_eq!(
        created["actor"],
        json!({"type": "user", "id": crud.admin.to_string(), "name": "ada@own.test"})
    );
    assert_eq!(created["request_id"], "r-1");
    assert_eq!(created["details"]["params"], json!({"group": "Sales"}));
    assert_eq!(created["details"]["diff"][0]["after"], "Sales");

    insert_event(
        &crud,
        now - Duration::days(1),
        "cli",
        "push_failed",
        json!({"kind": "call", "error": "invalid_token", "status": 410}),
    )
    .await;
    let failed = crud.get("/audit?result=fail").await;
    assert_eq!(failed.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(failed.body["items"][0]["action"], "push_failed");
    assert_eq!(failed.body["items"][0]["result"], "fail");
    assert_eq!(failed.body["items"][1]["source_ip"], "198.51.100.7");
    let pushes = crud.get("/audit?category=devices&result=fail").await;
    assert_eq!(pushes.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(pushes.body["items"][0]["action"], "push_failed");
    assert!(!failed.raw().contains("username_key"));
    let server = crud.get("/audit?category=server").await;
    assert_eq!(server.body["items"][0]["actor"]["type"], "server");
    assert_eq!(server.body["items"].as_array().unwrap().len(), 1);
    let admin_events = crud.get("/audit?category=admin&q=GROUP").await;
    assert_eq!(
        admin_events.body["items"].as_array().unwrap().len(),
        2,
        "{}",
        admin_events.summary()
    );
    let recent = crud.get("/audit?period=24h&category=admin&q=group").await;
    assert_eq!(
        recent.body["items"].as_array().unwrap().len(),
        1,
        "{}",
        recent.summary()
    );
    let window = crud
        .get(&format!(
            "/audit?from={}&to={}",
            (now - Duration::days(4)).date(),
            now.date()
        ))
        .await;
    assert_problem(
        &window,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn stored_actions_reach_the_console_as_contract_codes() {
    let crud = Crud::new().await;
    let now = OffsetDateTime::now_utc();
    for (offset, action) in [
        (5, "sign_in_succeeded"),
        (4, "refresh_reuse_detected"),
        (3, "password_changed"),
        (2, "credentials_delivered"),
        (1, "authorization_code_reuse"),
    ] {
        insert_event(
            &crud,
            now + Duration::minutes(10 - offset),
            "system",
            action,
            json!({}),
        )
        .await;
    }
    let listed = crud.get("/audit?period=24h&limit=5").await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.summary());
    let actions: Vec<&str> = listed.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        [
            "authorization_code_reuse",
            "credentials.delivered",
            "auth.password_changed",
            "auth.token_reuse",
            "auth.sign_in",
        ]
    );
    let found = crud.get("/audit?period=24h&q=AUTH.SIGN_IN").await;
    let found = found.body["items"].as_array().unwrap();
    assert_eq!(found[0]["action"], "auth.sign_in");
    assert!(
        found
            .iter()
            .all(|e| e["action"].as_str().unwrap().starts_with("auth.sign_in"))
    );
    let reused = crud
        .get("/audit?period=24h&category=sign_in&result=fail")
        .await;
    let reused: Vec<&str> = reused.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        reused[..2],
        ["authorization_code_reuse", "auth.token_reuse"]
    );
    let delivered = crud.get("/audit?period=24h&category=credentials").await;
    assert_eq!(
        delivered.body["items"][0]["action"],
        "credentials.delivered"
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn retention_removes_only_events_older_than_the_setting() {
    let crud = Crud::new().await;
    let now = OffsetDateTime::now_utc();
    insert_event(
        &crud,
        now - Duration::days(400),
        "system",
        "dev_mode_enabled",
        json!({}),
    )
    .await;
    insert_event(
        &crud,
        now - Duration::days(40),
        "system",
        "dev_mode_enabled",
        json!({}),
    )
    .await;
    insert_event(
        &crud,
        now - Duration::days(1),
        "system",
        "dev_mode_enabled",
        json!({}),
    )
    .await;
    let done = admin::clean_up(&crud.h.tokens, StdDuration::from_secs(365 * 86_400))
        .await
        .unwrap();
    assert_eq!(done.audit_events, 1);
    let done = admin::clean_up(&crud.h.tokens, StdDuration::from_secs(86_400 / 2)).await;
    assert!(done.is_err(), "events younger than 30 days stay: {done:?}");
    let left: i64 =
        sqlx::query_scalar("select count(*) from audit_event where action = 'dev_mode_enabled'")
            .fetch_one(&crud.h.pool)
            .await
            .unwrap();
    assert_eq!(left, 2);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn retention_counts_from_the_database_clock() {
    let crud = Crud::new().await;
    crud.h.clock.advance(Duration::days(2));
    let now: OffsetDateTime = sqlx::query_scalar("select now()")
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    for days in [31, 29] {
        insert_event(
            &crud,
            now - Duration::days(days),
            "system",
            "dev_mode_enabled",
            json!({}),
        )
        .await;
    }
    let done = admin::clean_up(&crud.h.tokens, StdDuration::from_secs(30 * 86_400))
        .await
        .unwrap();
    assert_eq!(done.audit_events, 1);
    crud.finish().await;
}
