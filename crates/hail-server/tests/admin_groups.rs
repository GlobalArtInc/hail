mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, assert_problem, etag};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use uuid::Uuid;

const KEY: &str = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7e";

async fn group(crud: &Crud, name: &str) -> Value {
    let reply = crud.post("/groups", Some(json!({"name": name}))).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    reply.body
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn groups_are_created_once_renamed_with_an_etag_and_deleted_with_their_links() {
    let crud = Crud::new().await;
    let key = [("idempotency-key", KEY)];
    let first = crud
        .call(
            Method::POST,
            "/groups",
            Some(json!({"name": " Sales "})),
            &key,
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.summary());
    assert_eq!(first.body["name"], "Sales");
    assert_eq!(first.body["source"], "local");
    let replay = crud
        .call(
            Method::POST,
            "/groups",
            Some(json!({"name": " Sales "})),
            &key,
        )
        .await;
    assert_eq!(replay.status, StatusCode::CREATED);
    assert_eq!(replay.headers["idempotency-replayed"], "true");
    assert_eq!(replay.body["id"], first.body["id"]);
    let taken = crud.post("/groups", Some(json!({"name": "SALES"}))).await;
    assert_problem(&taken, StatusCode::CONFLICT, "group_name_taken");
    assert_eq!(
        taken.body["errors"][0],
        json!({"field": "name", "code": "taken"})
    );
    assert_problem(
        &crud.post("/groups", Some(json!({"name": "  "}))).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );

    let id = first.body["id"].as_str().unwrap().to_owned();
    let path = format!("/groups/{id}");
    let current = etag(&crud.get(&path).await);
    let renamed = crud
        .call(
            Method::PATCH,
            &path,
            Some(json!({"name": "Field sales"})),
            &[("if-match", &current)],
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.summary());
    let stale = crud
        .call(
            Method::PATCH,
            &path,
            Some(json!({"name": "Other"})),
            &[("if-match", &current)],
        )
        .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );
    let without = crud.call(Method::DELETE, &path, None, &[]).await;
    assert_problem(
        &without,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    );

    let member = crud.h.user("bob@own.test", None, false).await;
    let added = crud
        .call(Method::PUT, &format!("{path}/members/{member}"), None, &[])
        .await;
    assert_eq!(added.status, StatusCode::NO_CONTENT, "{}", added.summary());
    sqlx::query(
        "insert into policy (id, org_id, scope, scope_id, settings) \
         values ($1, $2, 'group', $3, '{\"srtp_required\": true}')",
    )
    .bind(Uuid::now_v7())
    .bind(crud.h.scope.org_id())
    .bind(Uuid::parse_str(&id).unwrap())
    .execute(&crud.h.pool)
    .await
    .unwrap();
    let shown = crud.get(&path).await;
    assert_eq!(shown.body["member_count"], 1);
    assert_eq!(shown.body["override_count"], 1);

    let deleted = crud
        .call(Method::DELETE, &path, None, &[("if-match", &etag(&shown))])
        .await;
    assert_eq!(
        deleted.status,
        StatusCode::NO_CONTENT,
        "{}",
        deleted.summary()
    );
    assert_problem(&crud.get(&path).await, StatusCode::NOT_FOUND, "not_found");
    let left: i64 = sqlx::query_scalar(
        "select (select count(*) from group_member) + (select count(*) from policy)",
    )
    .fetch_one(&crud.h.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    for action in [
        "group.created",
        "group.updated",
        "group.member_added",
        "group.deleted",
    ] {
        assert_eq!(crud.audit_count(action).await, 1, "{action}");
    }
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn membership_is_idempotent_and_listed_by_name() {
    let crud = Crud::new().await;
    let created = group(&crud, "Support").await;
    let id = created["id"].as_str().unwrap().to_owned();
    let mut members = Vec::new();
    for (email, name) in [
        ("c@own.test", "Carol"),
        ("a@own.test", "anna"),
        ("b@own.test", "Bob"),
    ] {
        let user = crud.h.user(email, None, false).await;
        sqlx::query("update app_user set display_name = $2 where id = $1")
            .bind(user)
            .bind(name)
            .execute(&crud.h.pool)
            .await
            .unwrap();
        members.push(user);
    }
    for user in &members {
        for _ in 0..2 {
            let reply = crud
                .call(
                    Method::PUT,
                    &format!("/groups/{id}/members/{user}"),
                    None,
                    &[],
                )
                .await;
            assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
        }
    }
    assert_eq!(crud.audit_count("group.member_added").await, 3);
    let first = crud.get(&format!("/groups/{id}/members?limit=2")).await;
    assert_eq!(first.body["total"], 3, "{}", first.summary());
    let names: Vec<&str> = first.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["anna", "Bob"]);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let second = crud
        .get(&format!("/groups/{id}/members?limit=2&cursor={cursor}"))
        .await;
    assert_eq!(second.body["items"][0]["display_name"], "Carol");
    assert_problem(
        &crud
            .get(&format!("/groups/{id}/members?cursor={cursor}x"))
            .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_failed",
    );

    let user = members[0];
    for _ in 0..2 {
        let reply = crud
            .call(
                Method::DELETE,
                &format!("/groups/{id}/members/{user}"),
                None,
                &[],
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    }
    assert_eq!(crud.audit_count("group.member_removed").await, 1);
    let unknown_user = crud
        .call(
            Method::PUT,
            &format!("/groups/{id}/members/{}", Uuid::now_v7()),
            None,
            &[],
        )
        .await;
    assert_problem(&unknown_user, StatusCode::NOT_FOUND, "not_found");
    let unknown_group = crud
        .call(
            Method::DELETE,
            &format!("/groups/{}/members/{user}", Uuid::now_v7()),
            None,
            &[],
        )
        .await;
    assert_problem(&unknown_group, StatusCode::NOT_FOUND, "not_found");
    let listed = crud.get("/groups?q=SUPP").await;
    assert_eq!(listed.body["total"], 1);
    assert_eq!(listed.body["items"][0]["member_count"], 2);
    let user_filter = crud.get(&format!("/users?group_id={id}")).await;
    assert_eq!(user_filter.body["total"], 2, "{}", user_filter.summary());
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn groups_from_other_sources_take_no_members_through_any_route() {
    let crud = Crud::new().await;
    let claim = Uuid::now_v7();
    sqlx::query(
        "insert into app_group (id, org_id, name, source) values ($1, $2, 'Sales', 'claim')",
    )
    .bind(claim)
    .bind(crud.h.scope.org_id())
    .execute(&crud.h.pool)
    .await
    .unwrap();
    let local = group(&crud, "Support").await;
    let bob = crud.h.user("bob@own.test", None, false).await;
    let put = crud
        .call(
            Method::PUT,
            &format!("/groups/{claim}/members/{bob}"),
            None,
            &[],
        )
        .await;
    assert_problem(&put, StatusCode::CONFLICT, "conflict");
    let body = json!({
        "email": "eve@own.test",
        "display_name": "Eve",
        "attributes": {},
        "group_ids": [local["id"], claim.to_string()],
        "password": {"mode": "generate"},
    });
    let created = crud.post("/users", Some(body)).await;
    assert_problem(&created, StatusCode::CONFLICT, "conflict");
    let left: i64 = sqlx::query_scalar(
        "select (select count(*) from group_member) + \
         (select count(*) from app_user where email = 'eve@own.test')",
    )
    .fetch_one(&crud.h.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    crud.finish().await;
}
