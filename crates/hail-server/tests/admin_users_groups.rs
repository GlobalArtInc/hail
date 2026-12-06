mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use std::sync::Arc;

use admin_crud_support::{Crud, assert_problem};
use axum::http::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

fn new_user(email: &str, groups: &[Uuid]) -> Value {
    json!({
        "email": email,
        "display_name": "Group Member",
        "group_ids": groups.iter().map(Uuid::to_string).collect::<Vec<_>>(),
        "password": {"mode": "generate"},
    })
}

async fn group(crud: &Crud, name: &str) -> Uuid {
    let reply = crud.post("/groups", Some(json!({"name": name}))).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    Uuid::parse_str(reply.body["id"].as_str().unwrap()).unwrap()
}

async fn members(crud: &Crud, group: Uuid) -> i64 {
    sqlx::query_scalar("select count(*) from group_member where group_id = $1")
        .bind(group)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap()
}

async fn wait_for_lock_waiters(crud: &Crud, count: i64) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
        if waiting >= count {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the requests never waited for the groups"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn creates_listing_the_same_groups_in_opposite_orders_both_finish() {
    let crud = Arc::new(Crud::new().await);
    let first = group(&crud, "Sales").await;
    let second = group(&crud, "Support").await;
    let mut blocker = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_group where id = any($1) order by id for update")
        .bind(vec![first, second])
        .execute(&mut *blocker)
        .await
        .unwrap();
    let mut tasks = Vec::new();
    for (email, groups) in [
        ("forward@own.test", [first, second]),
        ("backward@own.test", [second, first]),
    ] {
        let crud = crud.clone();
        tasks.push(tokio::spawn(async move {
            crud.post("/users", Some(new_user(email, &groups))).await
        }));
    }
    wait_for_lock_waiters(&crud, 2).await;
    blocker.commit().await.unwrap();
    for task in tasks {
        let reply = task.await.unwrap();
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    }
    assert_eq!(members(&crud, first).await, 2);
    assert_eq!(members(&crud, second).await, 2);
    Arc::try_unwrap(crud).ok().unwrap().finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_unknown_group_is_reported_at_its_first_position_in_the_request() {
    let crud = Crud::new().await;
    let known = group(&crud, "Sales").await;
    let mut unknown = [Uuid::now_v7(), Uuid::now_v7()];
    unknown.sort();
    let [lower, higher] = unknown;
    for (groups, field) in [
        (vec![known, known, lower], "group_ids.2"),
        (vec![lower, higher], "group_ids.0"),
        (vec![higher, known, lower], "group_ids.0"),
        (vec![known, higher, lower, higher], "group_ids.1"),
    ] {
        let reply = crud
            .post("/users", Some(new_user("carol@own.test", &groups)))
            .await;
        assert_problem(
            &reply,
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        );
        assert_eq!(
            reply.body["errors"][0]["field"],
            field,
            "{}",
            reply.summary()
        );
    }
    assert_eq!(members(&crud, known).await, 0);
    crud.finish().await;
}
