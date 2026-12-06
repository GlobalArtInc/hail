#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use hail_proto::directory::DirectoryPage;
use hail_server::store::users::{self, NewUser, UserStatus};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::profile_support::{account, assign_user, server};
use crate::tokens_support::{DESKTOP_CLIENT, Harness, Reply, send};

pub const DIRECTORY: &str = "/api/v1/directory";

pub async fn person(h: &Harness, email: &str, name: Option<&str>, attributes: Value) -> Uuid {
    let user = NewUser {
        email: email.to_owned(),
        display_name: name.map(str::to_owned),
        attributes,
        must_change_password: false,
        dev_seeded: false,
    };
    users::create(&h.pool, &h.scope, &user).await.unwrap().id
}

pub async fn line(h: &Harness, user: Uuid, aor: &str, position: i32) -> Uuid {
    let pbx = server(h, "pbx.own.test").await;
    let id = account(h, pbx, aor).await;
    assign_user(h, id, user, position).await;
    id
}

pub async fn disable(h: &Harness, user: Uuid) {
    users::set_status(&h.pool, &h.scope, user, UserStatus::Disabled)
        .await
        .unwrap();
}

pub fn request(access: &str, query: &str) -> Request<Body> {
    Request::get(format!("{DIRECTORY}?{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {access}"))
        .header("Hail-Client", DESKTOP_CLIENT)
        .body(Body::empty())
        .unwrap()
}

pub async fn search_on(router: &Router, access: &str, query: &str) -> Reply {
    send(router, request(access, query)).await
}

pub async fn search(h: &Harness, access: &str, query: &str) -> Reply {
    search_on(&h.router, access, query).await
}

pub fn page(reply: &Reply) -> DirectoryPage {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    serde_json::from_str(reply.raw()).unwrap()
}

pub async fn names(h: &Harness, access: &str, text: &str) -> Vec<String> {
    let query = format!("q={}&limit=50", encoded(text));
    page(&search(h, access, &query).await)
        .entries
        .into_iter()
        .map(|entry| entry.name)
        .collect()
}

pub fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

pub fn refused(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(reply.status, status, "{}", reply.summary());
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(reply.body["code"], code, "{}", reply.summary());
    assert_eq!(reply.body["status"], json!(status.as_u16()));
}
