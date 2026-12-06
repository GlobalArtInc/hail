mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::{Crud, assert_problem};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use signin_support::PASSWORD;
use tokens_support::Reply;

const FOURTEEN: &str = "fourteen-chars";
const TWENTY: &str = "twenty-characters-ok";
const TEN: &str = "ten-chars!";

async fn set_min_length(crud: &Crud, min_length: u32) {
    let listed = crud.get("/auth-methods").await;
    let local = listed.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "local")
        .unwrap()
        .clone();
    let etag = local["etag"].as_str().unwrap().to_owned();
    let mut settings = local["settings"].clone();
    settings["min_length"] = json!(min_length);
    let saved = crud
        .call(
            Method::PATCH,
            "/auth-methods/local",
            Some(json!({"settings": settings})),
            &[("if-match", &etag)],
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.summary());
    assert_eq!(saved.body["settings"]["min_length"], min_length);
}

fn new_user(email: &str, password: &str) -> Value {
    json!({
        "email": email,
        "display_name": "Someone",
        "group_ids": [],
        "password": {"mode": "set", "value": password}
    })
}

async fn reset(crud: &Crud, user: uuid::Uuid, password: &str) -> Reply {
    crud.post(
        &format!("/users/{user}/reset-password"),
        Some(json!({
            "password": {"mode": "set", "value": password},
            "must_change": true,
            "sign_out_devices": false
        })),
    )
    .await
}

fn assert_too_short(reply: &Reply) {
    assert_problem(reply, StatusCode::UNPROCESSABLE_ENTITY, "validation_failed");
    assert_eq!(reply.body["errors"][0]["field"], "password.value");
    assert_eq!(reply.body["errors"][0]["code"], "too_short");
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_administrator_set_password_follows_the_stored_method_minimum() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let listed = crud.get("/auth-methods").await;
    assert_eq!(listed.body["items"][0]["settings"]["min_length"], 12);

    set_min_length(&crud, 20).await;
    assert_too_short(
        &crud
            .post("/users", Some(new_user("carol@own.test", FOURTEEN)))
            .await,
    );
    assert_too_short(&reset(&crud, bob, FOURTEEN).await);
    let created = crud
        .post("/users", Some(new_user("carol@own.test", TWENTY)))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.summary());
    let reset_long = reset(&crud, bob, TWENTY).await;
    assert_eq!(
        reset_long.status,
        StatusCode::OK,
        "{}",
        reset_long.summary()
    );

    set_min_length(&crud, 8).await;
    let created = crud
        .post("/users", Some(new_user("dave@own.test", TEN)))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.summary());
    let reset_short = reset(&crud, bob, TEN).await;
    assert_eq!(
        reset_short.status,
        StatusCode::OK,
        "{}",
        reset_short.summary()
    );
    crud.finish().await;
}
