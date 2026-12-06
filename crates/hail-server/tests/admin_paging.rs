mod admin_crud_support;
mod common;
mod signin_support;
mod tokens_support;

use admin_crud_support::Crud;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

async fn ids(crud: &Crud, path: &str) -> (Vec<String>, Value) {
    let reply = crud.get(path).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    let ids = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect();
    (ids, reply.body["next_cursor"].clone())
}

async fn one_by_one(crud: &Crud, path: &str) -> Vec<String> {
    let (all, _) = ids(crud, &format!("{path}?limit=100")).await;
    let mut paged = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let page = match cursor.as_str() {
            Some(cursor) => format!("{path}?limit=1&cursor={cursor}"),
            None => format!("{path}?limit=1"),
        };
        let (mut items, next) = ids(crud, &page).await;
        paged.append(&mut items);
        if next.is_null() || paged.len() > all.len() {
            break;
        }
        cursor = next;
    }
    assert_eq!(paged, all, "{path}");
    all
}

async fn created(crud: &Crud, path: &str, body: Value) -> String {
    let reply = crud.post(path, Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
    let item = reply.body.get("user").unwrap_or(&reply.body);
    item["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn name_cursors_follow_the_database_order_in_any_script() {
    let crud = Crud::new().await;
    let longest = "\u{1F600}".repeat(200);
    let mut users = Vec::new();
    for (index, name) in [
        "ΟΔΟΣ",
        "ΟΔΟΣ",
        "Οδος",
        "Борис",
        "борис",
        "АННА",
        "Äbc",
        "äbd",
        longest.as_str(),
        "Zed",
    ]
    .into_iter()
    .enumerate()
    {
        let body = json!({
            "email": format!("u{index}@own.test"),
            "display_name": name,
            "attributes": {},
            "group_ids": [],
            "password": {"mode": "generate"},
        });
        users.push(created(&crud, "/users", body).await);
    }
    assert_eq!(one_by_one(&crud, "/users").await.len(), users.len() + 1);

    let mut groups = Vec::new();
    for name in ["Οδος", "ΟΔΟΣ", "борис", "АННА", "Äbc", "zed"] {
        groups.push(created(&crud, "/groups", json!({"name": name})).await);
    }
    assert_eq!(one_by_one(&crud, "/groups").await.len(), groups.len());

    let members = format!("/groups/{}/members", groups[0]);
    for user in &users {
        let reply = crud
            .call(Method::PUT, &format!("{members}/{user}"), None, &[])
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    }
    assert_eq!(one_by_one(&crud, &members).await.len(), users.len());
    crud.finish().await;
}
