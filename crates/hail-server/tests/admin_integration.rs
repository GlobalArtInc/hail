mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, assert_problem};
use axum::http::{Method, StatusCode};
use hail_server::store::users::{self, UserStatus};
use serde_json::json;
use signin_support::PASSWORD;
use uuid::Uuid;

const VERSIONED: [&str; 8] = [
    "app_group",
    "app_user",
    "assignment",
    "auth_method",
    "device",
    "policy",
    "sip_account",
    "sip_server",
];
const KEY: &str = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d";

async fn user_version(crud: &Crud, id: Uuid) -> i64 {
    sqlx::query_scalar("select version from app_user where id = $1")
        .bind(id)
        .fetch_one(&crud.h.pool)
        .await
        .unwrap()
}

async fn event_kinds(crud: &Crud, user: Uuid) -> Vec<String> {
    sqlx::query_scalar("select kind from event where user_id = $1 order by id")
        .bind(user)
        .fetch_all(&crud.h.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn every_admin_table_moves_its_version_by_trigger_on_any_path() {
    let crud = Crud::new().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "select c.relname::text from pg_trigger t join pg_class c on c.oid = t.tgrelid \
         join pg_proc p on p.oid = t.tgfoid \
         where p.proname = 'next_row_version' and not t.tgisinternal order by 1",
    )
    .fetch_all(&crud.h.pool)
    .await
    .unwrap();
    assert_eq!(tables, VERSIONED);

    let before = user_version(&crud, crud.admin).await;
    users::set_must_change_password(&crud.h.pool, &crud.h.scope, crud.admin, false)
        .await
        .unwrap();
    assert_eq!(user_version(&crud, crud.admin).await, before + 1);
    users::set_status(&crud.h.pool, &crud.h.scope, crud.admin, UserStatus::Active)
        .await
        .unwrap();
    assert_eq!(user_version(&crud, crud.admin).await, before + 2);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn admin_revocations_write_device_and_session_events() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let app = crud.h.sign_in("bob@own.test", PASSWORD).await;
    let device = app.device_id.clone().unwrap();
    let revoked = crud.post(&format!("/devices/{device}/revoke"), None).await;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.summary());
    assert_eq!(
        event_kinds(&crud, bob).await,
        ["device_revoked", "session_revoked"]
    );

    crud.h.sign_in("bob@own.test", PASSWORD).await;
    let disabled = crud.post(&format!("/users/{bob}/disable"), None).await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.summary());
    assert_eq!(
        event_kinds(&crud, bob).await,
        [
            "device_revoked",
            "session_revoked",
            "device_revoked",
            "session_revoked"
        ]
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_idempotency_key_belongs_to_one_request_of_the_session() {
    let crud = Crud::new().await;
    let key = [("idempotency-key", KEY)];
    let group = json!({"name": "Sales"});
    let created = crud
        .call(Method::POST, "/groups", Some(group.clone()), &key)
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.summary());
    let replay = crud.call(Method::POST, "/groups", Some(group), &key).await;
    assert_eq!(replay.status, StatusCode::CREATED, "{}", replay.summary());
    assert_eq!(replay.headers["idempotency-replayed"], "true");
    assert_eq!(replay.body["id"], created.body["id"]);

    let user = json!({
        "email": "carol@own.test",
        "display_name": "Carol",
        "group_ids": [],
        "password": {"mode": "generate"}
    });
    let elsewhere = crud.call(Method::POST, "/users", Some(user), &key).await;
    assert_problem(&elsewhere, StatusCode::CONFLICT, "idempotency_conflict");
    let carol: i64 = sqlx::query_scalar("select count(*) from app_user where email = $1")
        .bind("carol@own.test")
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert_eq!(carol, 0);
    crud.finish().await;
}
