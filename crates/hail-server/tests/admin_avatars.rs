mod admin_crud_support;
mod avatar_support;
mod common;
mod isolation_support;
mod signin_support;
mod tokens_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use admin_crud_support::{Console, Crud, admin_user, assert_problem, etag, sign_in};
use avatar_support::{
    CURRENT, MISSING_VERSION, Raw, STALE, admin_request, assert_admin_missing, assert_missing,
    assert_picture, assert_refused, client_path, coloured_png, png, raw, reads_a_picture,
    selects_picture_bytes, statements_of,
};
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use futures_util::StreamExt;
use futures_util::stream;
use hail_server::api::{CredentialsApi, DIRECTORY_PATH, PROFILE_PATH};
use hail_server::avatar::MAX_INPUT_BYTES;
use hail_server::config::CredentialsConfig;
use hail_server::http::{self, MAX_CONCURRENT_BODIES};
use hail_server::oauth::OAuthState;
use hail_server::store::admin_roles::{self, AdminRole};
use hail_server::store::users::{self, UserStatus};
use image::{GenericImageView, ImageFormat};
use isolation_support::{fingerprint, foreign_organisation};
use serde_json::{Value, json};
use signin_support::PASSWORD;
use tokens_support::{DESKTOP_CLIENT, app_state, limits};
use uuid::Uuid;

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

async fn name(crud: &Crud, user: Uuid, display_name: &str) {
    sqlx::query("update app_user set display_name = $1 where org_id = $2 and id = $3")
        .bind(display_name)
        .bind(crud.h.scope.org_id())
        .bind(user)
        .execute(&crud.h.pool)
        .await
        .unwrap();
}

fn truncated(image: Vec<u8>) -> Vec<u8> {
    image[..image.len() / 2].to_vec()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_uploaded_picture_reaches_the_admin_view_the_directory_and_the_profile() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    name(&crud, bob, "Bob Builder").await;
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
        json!({"user": "Bob Builder", "version": token, "bytes": shown.body.len().to_string()})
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
    assert_eq!(details["params"], json!({"user": "bob@own.test"}));

    let query = format!("?v={token}");
    let admin_path = format!("{path}{query}");
    assert_admin_missing(&admin_call(&crud, &crud.console, Method::GET, &admin_path).await);
    assert_missing(
        &app(&crud, &access, &client_path(bob, &query)).await,
        MISSING_VERSION,
    );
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
    assert_admin_missing(&reply);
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
    let undeclared = put(&crud, bob, Some("image/gif"), garbage.clone()).await;
    assert_refused(
        &undeclared,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "avatar_unsupported_format",
    );
    let unknown = put(&crud, Uuid::now_v7(), Some("image/png"), garbage.clone()).await;
    assert_refused(&unknown, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    let dave = admin_user(&crud.h, "dave@own.test").await;
    let other = sign_in(&crud.h, dave).await;
    let reply = put_as(&crud, &other, bob, Some("image/png"), garbage).await;
    assert_refused(&reply, StatusCode::UNPROCESSABLE_ENTITY, "avatar_invalid");
    crud.finish().await;
}

fn token_of(reply: &Raw) -> String {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    reply.json()["avatar"].as_str().unwrap().to_owned()
}

fn watched(polled: &Arc<AtomicBool>) -> Body {
    let polled = polled.clone();
    Body::from_stream(stream::poll_fn(move |_| {
        polled.store(true, Ordering::SeqCst);
        Poll::<Option<Result<Bytes, std::io::Error>>>::Ready(None)
    }))
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_user_etag_moves_with_each_change_of_picture_and_only_then() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let detail = format!("/users/{bob}");
    let path = format!("/users/{bob}/avatar");
    let initial = etag(&crud.get(&detail).await);
    let events = profile_events(&crud, bob).await;

    let nothing = admin_call(&crud, &crud.console, Method::DELETE, &path).await;
    assert_eq!(nothing.status, StatusCode::OK, "{}", nothing.summary());
    assert_eq!(nothing.header(header::ETAG), Some(initial.as_str()));
    assert_eq!(etag(&crud.get(&detail).await), initial);
    assert_eq!(crud.audit_count("user.avatar_cleared").await, 0);
    assert_eq!(profile_events(&crud, bob).await, events);

    let stored = put(&crud, bob, Some("image/png"), png(64, 64)).await;
    let uploaded = etag(&crud.get(&detail).await);
    assert_ne!(uploaded, initial);
    assert_eq!(stored.header(header::ETAG), Some(uploaded.as_str()));
    let change = json!({"display_name": "Robert", "must_change_password": false});
    let stale = crud
        .call(
            Method::PATCH,
            &detail,
            Some(change),
            &[("if-match", &initial)],
        )
        .await;
    assert_problem(
        &stale,
        StatusCode::PRECONDITION_FAILED,
        "precondition_failed",
    );

    let again = put(&crud, bob, Some("image/png"), png(64, 64)).await;
    assert_eq!(again.header(header::ETAG), Some(uploaded.as_str()));
    assert_eq!(etag(&crud.get(&detail).await), uploaded);
    assert_eq!(crud.audit_count("user.avatar_set").await, 1);
    assert_eq!(profile_events(&crud, bob).await, events + 1);

    let cleared = admin_call(&crud, &crud.console, Method::DELETE, &path).await;
    let emptied = etag(&crud.get(&detail).await);
    assert_ne!(emptied, uploaded);
    assert_eq!(cleared.header(header::ETAG), Some(emptied.as_str()));
    let repeated = admin_call(&crud, &crud.console, Method::DELETE, &path).await;
    assert_eq!(repeated.header(header::ETAG), Some(emptied.as_str()));
    assert_eq!(etag(&crud.get(&detail).await), emptied);
    assert_eq!(crud.audit_count("user.avatar_cleared").await, 1);
    assert_eq!(profile_events(&crud, bob).await, events + 2);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_different_picture_replaces_the_stored_one() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let first = token_of(
        &put(
            &crud,
            bob,
            Some("image/png"),
            coloured_png(64, 64, [200, 60, 30]),
        )
        .await,
    );
    let blue = [20, 90, 220];
    let second = token_of(&put(&crud, bob, Some("image/png"), coloured_png(80, 80, blue)).await);
    assert_ne!(first, second);

    let path = format!("/users/{bob}/avatar?v={second}");
    let shown = admin_call(&crud, &crud.console, Method::GET, &path).await;
    assert_picture(&shown, CURRENT, &second);
    let decoded = image::load_from_memory_with_format(&shown.body, ImageFormat::Jpeg)
        .unwrap()
        .to_rgb8();
    let centre = decoded.get_pixel(128, 128).0;
    for (got, wanted) in centre.iter().zip(blue) {
        assert!(got.abs_diff(wanted) <= 8, "{centre:?}");
    }

    let audit = audit_rows(&crud, "user.avatar_set").await;
    let versions: Vec<&Value> = audit
        .iter()
        .map(|(_, details)| &details["params"]["version"])
        .collect();
    assert_eq!(versions, [&json!(first), &json!(second)]);
    let updated_by: Option<Uuid> =
        sqlx::query_scalar("select updated_by from user_avatar where org_id = $1 and user_id = $2")
            .bind(crud.h.scope.org_id())
            .bind(bob)
            .fetch_one(&crud.h.pool)
            .await
            .unwrap();
    assert_eq!(updated_by, Some(crud.admin));
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_picture_of_exactly_the_size_limit_is_accepted() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let mut exact = png(64, 64);
    exact.resize(MAX_INPUT_BYTES, 0);
    let stored = put(&crud, bob, Some("image/png"), exact).await;
    assert_eq!(stored.status, StatusCode::OK, "{}", stored.summary());
    assert!(stored.json()["avatar"].is_string());
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn administrators_still_see_the_picture_of_a_disabled_user() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let access = crud.h.sign_in("ada@own.test", PASSWORD).await.access;
    let token = token_of(&put(&crud, bob, Some("image/png"), png(64, 64)).await);
    users::set_status(&crud.h.pool, &crud.h.scope, bob, UserStatus::Disabled)
        .await
        .unwrap();
    let query = format!("?v={token}");
    let path = format!("/users/{bob}/avatar{query}");
    let shown = admin_call(&crud, &crud.console, Method::GET, &path).await;
    assert_picture(&shown, CURRENT, &token);
    assert_missing(
        &app(&crud, &access, &client_path(bob, &query)).await,
        MISSING_VERSION,
    );

    let tag = format!("\"{token}\"");
    for (query, cache) in [(query.as_str(), CURRENT), ("", STALE)] {
        let path = format!("/users/{bob}/avatar{query}");
        let mut request = admin_request(&crud.console, Method::GET, &path, None, Body::empty());
        request
            .headers_mut()
            .insert(header::IF_NONE_MATCH, tag.parse().unwrap());
        let held = raw(&crud.h.router, request).await;
        assert_eq!(held.status, StatusCode::NOT_MODIFIED, "{query}");
        assert!(held.body.is_empty());
        assert_eq!(held.header(header::CACHE_CONTROL), Some(cache), "{query}");
        assert_eq!(held.header(header::ETAG), Some(tag.as_str()));
        assert_eq!(held.header(header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
        assert_eq!(
            held.header(header::CONTENT_SECURITY_POLICY),
            Some("default-src 'none'")
        );
        assert_eq!(held.header(header::PRAGMA), None);
    }
    let path = format!("/users/{}/avatar{query}", crud.admin);
    let mut request = admin_request(&crud.console, Method::GET, &path, None, Body::empty());
    request
        .headers_mut()
        .insert(header::IF_NONE_MATCH, tag.parse().unwrap());
    assert_admin_missing(&raw(&crud.h.router, request).await);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_upload_for_a_user_outside_the_organisation_is_refused_before_its_body_is_read() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let foreign = foreign_organisation(&crud.h.pool).await;
    for target in [Uuid::now_v7(), foreign.user] {
        let polled = Arc::new(AtomicBool::new(false));
        let path = format!("/users/{target}/avatar");
        let request = admin_request(
            &crud.console,
            Method::PUT,
            &path,
            Some("image/png"),
            watched(&polled),
        );
        let reply = raw(&crud.h.router, request).await;
        assert_refused(&reply, StatusCode::NOT_FOUND, "not_found");
        assert!(!polled.load(Ordering::SeqCst), "{target}");
    }
    let polled = Arc::new(AtomicBool::new(false));
    let path = format!("/users/{bob}/avatar");
    let request = admin_request(
        &crud.console,
        Method::PUT,
        &path,
        Some("image/png"),
        watched(&polled),
    );
    let reply = raw(&crud.h.router, request).await;
    assert_refused(
        &reply,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "avatar_unsupported_format",
    );
    assert!(polled.load(Ordering::SeqCst));
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_upload_while_every_body_reader_is_busy_changes_nothing() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let oauth = OAuthState::new(crud.h.tokens.clone(), limits(10_000, 100_000))
        .with_signin(crud.h.signin.clone(), 10_000);
    let readers = oauth.body_readers();
    let router = http::app_router_with(
        app_state(crud.h.pool.clone()),
        oauth,
        CredentialsApi::new(&CredentialsConfig::default()),
        true,
    );
    let path = format!("/users/{bob}/avatar");
    let upload =
        |body: Body| admin_request(&crud.console, Method::PUT, &path, Some("image/png"), body);
    let held = readers
        .try_acquire_many(u32::try_from(MAX_CONCURRENT_BODIES).unwrap())
        .unwrap();
    let busy = raw(&router, upload(Body::from(png(64, 64)))).await;
    assert_refused(
        &busy,
        StatusCode::SERVICE_UNAVAILABLE,
        "service_unavailable",
    );
    assert_eq!(busy.header(header::RETRY_AFTER), Some("5"));
    drop(held);
    assert_eq!(crud.audit_count("user.avatar_set").await, 0);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn uploads_queued_behind_a_lock_on_the_user_write_once() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let events = profile_events(&crud, bob).await;
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where org_id = $1 and id = $2 for no key update")
        .bind(crud.h.scope.org_id())
        .bind(bob)
        .execute(&mut *holder)
        .await
        .unwrap();
    let release = async {
        crud.wait_for_lock_waiters(2).await;
        holder.commit().await.unwrap();
    };
    let (first, second, ()) = tokio::join!(
        put(&crud, bob, Some("image/png"), png(64, 64)),
        put(&crud, bob, Some("image/png"), png(64, 64)),
        release,
    );
    assert_eq!(token_of(&first), token_of(&second));
    assert_eq!(crud.audit_count("user.avatar_set").await, 1);
    assert_eq!(profile_events(&crud, bob).await, events + 1);
    crud.finish().await;
}

async fn picture_row_is_free(crud: &Crud, user: Uuid) -> bool {
    let free: Option<Uuid> = sqlx::query_scalar(
        "select user_id from user_avatar where org_id = $1 and user_id = $2 \
         and source = 'upload' for update skip locked",
    )
    .bind(crud.h.scope.org_id())
    .bind(user)
    .fetch_optional(&crud.h.pool)
    .await
    .unwrap();
    free.is_some()
}

async fn lock_user(crud: &Crud, user: Uuid) -> sqlx::Transaction<'static, sqlx::Postgres> {
    let mut holder = crud.h.pool.begin().await.unwrap();
    sqlx::query("select id from app_user where org_id = $1 and id = $2 for no key update")
        .bind(crud.h.scope.org_id())
        .bind(user)
        .execute(&mut *holder)
        .await
        .unwrap();
    holder
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn clearing_queued_behind_a_lock_on_the_user_waits_before_it_touches_the_picture() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    put(&crud, bob, Some("image/png"), png(64, 64)).await;
    let events = profile_events(&crud, bob).await;
    let holder = lock_user(&crud, bob).await;
    let path = format!("/users/{bob}/avatar");
    let release = async {
        crud.wait_for_lock_waiters(1).await;
        let free = picture_row_is_free(&crud, bob).await;
        holder.commit().await.unwrap();
        free
    };
    let (cleared, free) = tokio::join!(
        admin_call(&crud, &crud.console, Method::DELETE, &path),
        release
    );
    assert!(
        free,
        "the request touched the picture before it locked the user"
    );
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.summary());
    assert!(cleared.json().get("avatar").is_none());
    assert_eq!(crud.audit_count("user.avatar_cleared").await, 1);
    assert_eq!(profile_events(&crud, bob).await, events + 1);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_replacing_upload_queued_behind_a_lock_on_the_user_waits_before_it_touches_the_picture() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let first = token_of(&put(&crud, bob, Some("image/png"), png(64, 64)).await);
    let holder = lock_user(&crud, bob).await;
    let replacement = coloured_png(64, 64, [10, 200, 90]);
    let release = async {
        crud.wait_for_lock_waiters(1).await;
        let free = picture_row_is_free(&crud, bob).await;
        holder.commit().await.unwrap();
        free
    };
    let (stored, free) = tokio::join!(put(&crud, bob, Some("image/png"), replacement), release);
    assert!(
        free,
        "the request touched the picture before it locked the user"
    );
    assert_ne!(token_of(&stored), first);
    assert_eq!(crud.audit_count("user.avatar_set").await, 2);
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_audit_names_the_user_by_display_name_or_else_by_email() {
    let crud = Crud::new().await;
    let carol = crud.h.user("carol@own.test", Some(PASSWORD), false).await;
    let dave = crud.h.user("dave@own.test", Some(PASSWORD), false).await;
    name(&crud, dave, "Dave Diver").await;
    put(&crud, carol, Some("image/png"), png(64, 64)).await;
    put(&crud, dave, Some("image/png"), png(64, 64)).await;
    let set = audit_rows(&crud, "user.avatar_set").await;
    let named: Vec<(&str, &Value)> = set
        .iter()
        .map(|(target, details)| (target.as_deref().unwrap(), &details["params"]["user"]))
        .collect();
    assert_eq!(
        named,
        [
            (format!("user:{carol}").as_str(), &json!("carol@own.test")),
            (format!("user:{dave}").as_str(), &json!("Dave Diver")),
        ]
    );
    let cleared = admin_call(
        &crud,
        &crud.console,
        Method::DELETE,
        &format!("/users/{dave}/avatar"),
    )
    .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.summary());
    let rows = audit_rows(&crud, "user.avatar_cleared").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1["params"], json!({"user": "Dave Diver"}));
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_admin_revalidation_with_a_matching_tag_does_not_read_the_picture_bytes() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let token = token_of(&put(&crud, bob, Some("image/png"), png(64, 64)).await);
    let path = format!("/users/{bob}/avatar");
    for (tag, status) in [
        (format!("\"{token}\""), StatusCode::NOT_MODIFIED),
        ("\"h00000000000000ff\"".to_owned(), StatusCode::OK),
    ] {
        let mut request = admin_request(&crud.console, Method::GET, &path, None, Body::empty());
        request
            .headers_mut()
            .insert(header::IF_NONE_MATCH, tag.parse().unwrap());
        let (reply, statements) = statements_of(raw(&crud.h.router, request)).await;
        assert_eq!(reply.status, status, "{tag}");
        assert!(reads_a_picture(&statements), "{tag}: {statements:?}");
        assert_eq!(
            selects_picture_bytes(&statements),
            status == StatusCode::OK,
            "{tag}: {statements:?}"
        );
    }
    crud.finish().await;
}
