mod admin_crud_support;
mod avatar_support;
mod common;
mod isolation_support;
mod signin_support;
mod tokens_support;

use std::time::Duration;

use admin_crud_support::{ADMIN_BASE, Console, Crud, admin_user, sign_in};
use avatar_support::{
    CURRENT, Raw, assert_missing, assert_picture, assert_refused, client_path, png, raw,
};
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use futures_util::StreamExt;
use futures_util::stream;
use hail_server::api::{DIRECTORY_PATH, PROFILE_PATH};
use hail_server::avatar::MAX_INPUT_BYTES;
use hail_server::store::admin_roles::{self, AdminRole};
use image::{GenericImageView, ImageFormat};
use isolation_support::{fingerprint, foreign_organisation};
use serde_json::{Value, json};
use signin_support::PASSWORD;
use tokens_support::{DESKTOP_CLIENT, ISSUER};
use uuid::Uuid;

fn admin_request(
    console: &Console,
    method: Method,
    path: &str,
    content_type: Option<&str>,
    body: Body,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("{ADMIN_BASE}{path}"))
        .header(header::COOKIE, &console.cookie)
        .header(header::ORIGIN, ISSUER)
        .header("sec-fetch-site", "same-origin")
        .header("x-csrf-token", &console.csrf);
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    builder.body(body).unwrap()
}

async fn put_as(
    crud: &Crud,
    console: &Console,
    user: Uuid,
    content_type: Option<&str>,
    image: Vec<u8>,
) -> Raw {
    let path = format!("/users/{user}/avatar");
    let request = admin_request(console, Method::PUT, &path, content_type, Body::from(image));
    raw(&crud.h.router, request).await
}

async fn put(crud: &Crud, user: Uuid, content_type: Option<&str>, image: Vec<u8>) -> Raw {
    put_as(crud, &crud.console, user, content_type, image).await
}

async fn admin_call(crud: &Crud, console: &Console, method: Method, path: &str) -> Raw {
    raw(
        &crud.h.router,
        admin_request(console, method, path, None, Body::empty()),
    )
    .await
}

async fn app(crud: &Crud, access: &str, path: &str) -> Raw {
    let request = Request::get(path)
        .header(header::AUTHORIZATION, format!("Bearer {access}"))
        .header("Hail-Client", DESKTOP_CLIENT)
        .body(Body::empty())
        .unwrap();
    raw(&crud.h.router, request).await
}

async fn profile_events(crud: &Crud, user: Uuid) -> i64 {
    sqlx::query_scalar(
        "select count(*) from event where org_id = $1 and user_id = $2 and kind = 'profile_changed'",
    )
    .bind(crud.h.scope.org_id())
    .bind(user)
    .fetch_one(&crud.h.pool)
    .await
    .unwrap()
}

async fn audit_rows(crud: &Crud, action: &str) -> Vec<(Option<String>, Value)> {
    sqlx::query_as("select target, details from audit_event where action = $1 order by at, id")
        .bind(action)
        .fetch_all(&crud.h.pool)
        .await
        .unwrap()
}

fn directory_avatar(page: &Raw) -> Value {
    assert_eq!(page.status, StatusCode::OK, "{}", page.summary());
    let entries = page.json()["entries"].as_array().unwrap().clone();
    assert_eq!(entries.len(), 1, "{}", page.summary());
    entries[0].get("avatar").cloned().unwrap_or(Value::Null)
}

fn truncated(image: Vec<u8>) -> Vec<u8> {
    image[..image.len() / 2].to_vec()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_uploaded_picture_reaches_the_admin_view_the_directory_and_the_profile() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let access = crud.h.sign_in("bob@own.test", PASSWORD).await.access;
    let before = app(&crud, &access, PROFILE_PATH).await;
    assert_eq!(before.json()["user"]["id"], json!(bob.to_string()));
    assert!(before.json()["user"].get("avatar").is_none());
    let events = profile_events(&crud, bob).await;

    let stored = put(&crud, bob, Some("image/png"), png(300, 200)).await;
    assert_eq!(stored.status, StatusCode::OK, "{}", stored.summary());
    let view = stored.json();
    let token = view["avatar"].as_str().unwrap().to_owned();
    assert_eq!(token.len(), 17);
    assert!(token.starts_with('h'));
    assert!(
        token[1..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
    assert_eq!(view["id"], json!(bob.to_string()));
    assert!(view["accounts"].is_array() && view["activity"].is_array());
    assert_eq!(stored.header(header::ETAG), view["etag"].as_str());

    let detail = crud.get(&format!("/users/{bob}")).await;
    assert_eq!(detail.body["avatar"], json!(token));
    let list = crud.get("/users").await;
    for item in list.body["items"].as_array().unwrap() {
        let expected = if item["id"] == json!(bob.to_string()) {
            json!(token)
        } else {
            Value::Null
        };
        assert_eq!(item.get("avatar").cloned().unwrap_or(Value::Null), expected);
    }

    let query = format!("?v={token}");
    let shown = admin_call(
        &crud,
        &crud.console,
        Method::GET,
        &format!("/users/{bob}/avatar{query}"),
    )
    .await;
    assert_picture(&shown, CURRENT, &token);
    let decoded = image::load_from_memory_with_format(&shown.body, ImageFormat::Jpeg).unwrap();
    assert_eq!(decoded.dimensions(), (256, 256));
    let served = app(&crud, &access, &client_path(bob, &query)).await;
    assert_picture(&served, CURRENT, &token);
    assert_eq!(served.body, shown.body);

    let page = app(&crud, &access, &format!("{DIRECTORY_PATH}?q=bob")).await;
    assert_eq!(directory_avatar(&page), json!(token));
    let after = app(&crud, &access, PROFILE_PATH).await;
    assert_eq!(after.json()["user"]["avatar"], json!(token));
    assert_ne!(after.header(header::ETAG), before.header(header::ETAG));
    assert_eq!(profile_events(&crud, bob).await, events + 1);

    let audit = audit_rows(&crud, "user.avatar_set").await;
    assert_eq!(audit.len(), 1);
    let (target, details) = &audit[0];
    assert_eq!(target.as_deref(), Some(format!("user:{bob}").as_str()));
    assert_eq!(
        details["params"],
        json!({"user": bob.to_string(), "version": token, "bytes": shown.body.len().to_string()})
    );
    assert!(details.to_string().len() < 1024, "{details}");

    let again = put(&crud, bob, Some("image/png"), png(300, 200)).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.summary());
    assert_eq!(again.json()["avatar"], json!(token));
    assert_eq!(audit_rows(&crud, "user.avatar_set").await.len(), 1);
    assert_eq!(profile_events(&crud, bob).await, events + 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn clearing_a_picture_removes_its_token_everywhere_and_can_be_repeated() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let access = crud.h.sign_in("bob@own.test", PASSWORD).await.access;
    let stored = put(&crud, bob, Some("image/png"), png(64, 64)).await;
    let token = stored.json()["avatar"].as_str().unwrap().to_owned();
    let events = profile_events(&crud, bob).await;

    let path = format!("/users/{bob}/avatar");
    for round in 0..2 {
        let cleared = admin_call(&crud, &crud.console, Method::DELETE, &path).await;
        assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.summary());
        assert!(cleared.json().get("avatar").is_none(), "round {round}");
        assert!(cleared.json()["accounts"].is_array());
        assert_eq!(audit_rows(&crud, "user.avatar_cleared").await.len(), 1);
        assert_eq!(profile_events(&crud, bob).await, events + 1);
    }
    let (_, details) = &audit_rows(&crud, "user.avatar_cleared").await[0];
    assert_eq!(details["params"], json!({"user": bob.to_string()}));

    let query = format!("?v={token}");
    let admin_path = format!("{path}{query}");
    assert_missing(&admin_call(&crud, &crud.console, Method::GET, &admin_path).await);
    assert_missing(&app(&crud, &access, &client_path(bob, &query)).await);
    let page = app(&crud, &access, &format!("{DIRECTORY_PATH}?q=bob")).await;
    assert_eq!(directory_avatar(&page), Value::Null);
    let profile = app(&crud, &access, PROFILE_PATH).await;
    assert!(profile.json()["user"].get("avatar").is_none());
    assert!(
        crud.get(&format!("/users/{bob}"))
            .await
            .body
            .get("avatar")
            .is_none()
    );
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn pictures_that_break_the_rules_change_nothing() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec();
    for (content_type, image, status, code) in [
        (
            Some("image/png"),
            gif,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "avatar_unsupported_format",
        ),
        (
            Some("image/gif"),
            png(64, 64),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "avatar_unsupported_format",
        ),
        (
            None,
            png(64, 64),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "avatar_unsupported_format",
        ),
        (
            Some("image/jpeg"),
            png(64, 64),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "avatar_unsupported_format",
        ),
        (
            Some("image/png"),
            png(8, 8),
            StatusCode::UNPROCESSABLE_ENTITY,
            "avatar_dimensions",
        ),
        (
            Some("image/png"),
            truncated(png(64, 64)),
            StatusCode::UNPROCESSABLE_ENTITY,
            "avatar_invalid",
        ),
    ] {
        let reply = put(&crud, bob, content_type, image).await;
        assert_refused(&reply, status, code);
    }

    let mut oversized = png(64, 64);
    oversized.resize(MAX_INPUT_BYTES + 1, 0);
    let endless =
        stream::iter([Ok::<_, std::io::Error>(Bytes::from(oversized))]).chain(stream::pending());
    let request = admin_request(
        &crud.console,
        Method::PUT,
        &format!("/users/{bob}/avatar"),
        Some("image/png"),
        Body::from_stream(endless),
    );
    let reply = tokio::time::timeout(Duration::from_secs(5), raw(&crud.h.router, request))
        .await
        .expect("the body is refused as soon as it passes the limit");
    assert_refused(&reply, StatusCode::PAYLOAD_TOO_LARGE, "avatar_too_large");

    let unknown = put(&crud, Uuid::now_v7(), Some("image/png"), png(64, 64)).await;
    assert_refused(&unknown, StatusCode::NOT_FOUND, "not_found");
    assert!(
        crud.get(&format!("/users/{bob}"))
            .await
            .body
            .get("avatar")
            .is_none()
    );
    assert!(audit_rows(&crud, "user.avatar_set").await.is_empty());
    let stored: i64 = sqlx::query_scalar("select count(*) from user_avatar")
        .fetch_one(&crud.h.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_administrators_change_pictures_and_only_in_their_organisation() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let carol = admin_user(&crud.h, "carol@own.test").await;
    let demoted = sign_in(&crud.h, carol).await;
    admin_roles::revoke(&crud.h.pool, &crud.h.scope, carol, AdminRole::Admin)
        .await
        .unwrap();
    let refused = put_as(&crud, &demoted, bob, Some("image/png"), png(64, 64)).await;
    assert_refused(&refused, StatusCode::FORBIDDEN, "forbidden");
    let path = format!("/users/{bob}/avatar");
    for method in [Method::GET, Method::DELETE] {
        let reply = admin_call(&crud, &demoted, method, &path).await;
        assert_refused(&reply, StatusCode::FORBIDDEN, "forbidden");
    }

    let foreign = foreign_organisation(&crud.h.pool).await;
    let untouched = fingerprint(&crud.h.pool, foreign.org).await;
    let stranger = format!("/users/{}/avatar", foreign.user);
    let reply = put(&crud, foreign.user, Some("image/png"), png(64, 64)).await;
    assert_refused(&reply, StatusCode::NOT_FOUND, "not_found");
    let reply = admin_call(&crud, &crud.console, Method::DELETE, &stranger).await;
    assert_refused(&reply, StatusCode::NOT_FOUND, "not_found");
    let reply = admin_call(&crud, &crud.console, Method::GET, &stranger).await;
    assert_missing(&reply);
    assert_eq!(fingerprint(&crud.h.pool, foreign.org).await, untouched);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn uploads_are_limited_per_administrator() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let garbage = truncated(png(64, 64));
    for _ in 0..30 {
        let reply = put(&crud, bob, Some("image/png"), garbage.clone()).await;
        assert_refused(&reply, StatusCode::UNPROCESSABLE_ENTITY, "avatar_invalid");
    }
    let limited = put(&crud, bob, Some("image/png"), garbage.clone()).await;
    assert_refused(&limited, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert!(limited.header(header::RETRY_AFTER).is_some());
    let dave = admin_user(&crud.h, "dave@own.test").await;
    let other = sign_in(&crud.h, dave).await;
    let reply = put_as(&crud, &other, bob, Some("image/png"), garbage).await;
    assert_refused(&reply, StatusCode::UNPROCESSABLE_ENTITY, "avatar_invalid");
    crud.finish().await;
}
