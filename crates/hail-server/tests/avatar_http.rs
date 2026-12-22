mod admin_crud_support;
mod avatar_support;
mod common;
mod isolation_support;
mod signin_support;
mod tokens_support;

use std::time::Instant;

use admin_crud_support::Crud;
use avatar_support::{
    CURRENT, MISSING, MISSING_VERSION, Raw, STALE, admin_request, assert_missing, assert_picture,
    assert_refused, client_path, png, raw, reads_a_picture, selects_picture_bytes, statements_of,
};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_server::api::{AvatarApi, AvatarSettings, avatar_router};
use hail_server::avatar::{QUEUE_WAIT, processing_slots};
use hail_server::store::avatars::{self, NewUpload};
use hail_server::store::users::{self, UserStatus};
use isolation_support::foreign_organisation;
use signin_support::PASSWORD;
use tokens_support::{DESKTOP_CLIENT, Harness};
use uuid::Uuid;

const VERSION: &str = "h0123456789abcdef";
const IMAGE: &[u8] = b"\xff\xd8\xff\xe0stored\xff\xd9";

async fn upload(h: &Harness, user: Uuid) {
    let mut connection = h.pool.acquire().await.unwrap();
    let upload = NewUpload {
        image: IMAGE,
        version: VERSION,
        updated_by: user,
    };
    avatars::set_upload(&mut connection, &h.scope, user, &upload)
        .await
        .unwrap();
}

async fn fetch(router: &Router, access: Option<&str>, path: &str, extra: &[(&str, &str)]) -> Raw {
    let mut builder = Request::get(path).header("Hail-Client", DESKTOP_CLIENT);
    if let Some(access) = access {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {access}"));
    }
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    raw(router, builder.body(Body::empty()).unwrap()).await
}

async fn set_status(h: &Harness, user: Uuid, status: UserStatus) {
    users::set_status(&h.pool, &h.scope, user, status)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn pictures_are_cached_by_version_and_revalidated_by_their_tag() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    upload(&h, bob).await;
    let access = h.sign_in(ada, None).await.access;
    let tag = format!("\"{VERSION}\"");
    for (query, cache) in [
        (format!("?v={VERSION}"), CURRENT),
        ("?v=h00000000000000ff".to_owned(), STALE),
        (String::new(), STALE),
    ] {
        let path = client_path(bob, &query);
        let fresh = fetch(&h.router, Some(&access), &path, &[]).await;
        assert_picture(&fresh, cache, VERSION);
        assert_eq!(fresh.body, IMAGE, "{query}");
        let held = fetch(&h.router, Some(&access), &path, &[("If-None-Match", &tag)]).await;
        assert_eq!(held.status, StatusCode::NOT_MODIFIED, "{query}");
        assert_eq!(held.header(header::CACHE_CONTROL), Some(cache), "{query}");
        assert_eq!(held.header(header::ETAG), Some(tag.as_str()));
        assert!(held.body.is_empty());
        let other = fetch(
            &h.router,
            Some(&access),
            &path,
            &[("If-None-Match", "\"h00000000000000ff\"")],
        )
        .await;
        assert_eq!(other.status, StatusCode::OK, "{query}");
    }
    let none = fetch(&h.router, Some(&access), &client_path(ada, ""), &[]).await;
    assert_missing(&none, MISSING);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_active_users_of_the_organisation_have_a_picture() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    upload(&h, bob).await;
    let access = h.sign_in(ada, None).await.access;
    let foreign = foreign_organisation(&h.pool).await;
    let path = client_path(bob, &format!("?v={VERSION}"));

    set_status(&h, bob, UserStatus::Disabled).await;
    let held = format!("\"{VERSION}\"");
    for (query, cache) in [("", MISSING), ("?v=h0123456789abcdef", MISSING_VERSION)] {
        let paths = [
            client_path(bob, query),
            client_path(ada, query),
            client_path(foreign.user, query),
            client_path(Uuid::now_v7(), query),
            format!("/api/v1/users/not-a-user/avatar{query}"),
            format!("/api/v1/users/{}/avatar{query}", bob.simple()),
        ];
        let first = fetch(&h.router, Some(&access), &paths[0], &[]).await;
        assert_missing(&first, cache);
        for path in &paths {
            for extra in [&[][..], &[("If-None-Match", held.as_str())][..]] {
                let reply = fetch(&h.router, Some(&access), path, extra).await;
                assert_eq!(reply.status, first.status, "{path} {extra:?}");
                assert_eq!(reply.headers, first.headers, "{path} {extra:?}");
                assert_eq!(reply.body, first.body, "{path} {extra:?}");
            }
        }
    }
    set_status(&h, bob, UserStatus::Active).await;
    assert_picture(
        &fetch(&h.router, Some(&access), &path, &[]).await,
        CURRENT,
        VERSION,
    );
    let revalidated = fetch(&h.router, Some(&access), &path, &[("If-None-Match", &held)]).await;
    assert_eq!(revalidated.status, StatusCode::NOT_MODIFIED);

    let anonymous = fetch(&h.router, None, &path, &[]).await;
    assert_refused(&anonymous, StatusCode::UNAUTHORIZED, "unauthorized");
    let forged = fetch(&h.router, Some("forged.token.value"), &path, &[]).await;
    assert_refused(&forged, StatusCode::UNAUTHORIZED, "invalid_token");
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn picture_requests_are_limited_per_user() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    upload(&h, bob).await;
    let ada_access = h.sign_in(ada, None).await.access;
    let bob_access = h.sign_in(bob, None).await.access;
    assert_eq!(AvatarSettings::default().per_user_per_minute, 600);
    let settings = AvatarSettings {
        per_user_per_minute: 2,
        ..AvatarSettings::default()
    };
    let router = avatar_router(h.tokens.clone(), AvatarApi::new(&settings));
    let path = client_path(bob, "");
    for _ in 0..2 {
        assert_picture(
            &fetch(&router, Some(&ada_access), &path, &[]).await,
            STALE,
            VERSION,
        );
    }
    let limited = fetch(&router, Some(&ada_access), &path, &[]).await;
    assert_refused(&limited, StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert!(limited.header(header::RETRY_AFTER).is_some());
    assert_picture(
        &fetch(&router, Some(&bob_access), &path, &[]).await,
        STALE,
        VERSION,
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_upload_while_every_processing_slot_is_taken_is_refused_as_busy() {
    let crud = Crud::new().await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let path = format!("/users/{bob}/avatar");
    let upload = || {
        admin_request(
            &crud.console,
            Method::PUT,
            &path,
            Some("image/png"),
            Body::from(png(64, 64)),
        )
    };
    let held = processing_slots().acquire().await.unwrap();
    let started = Instant::now();
    let busy = raw(&crud.h.router, upload()).await;
    assert!(started.elapsed() >= QUEUE_WAIT);
    drop(held);
    assert_refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "avatar_busy");
    assert_eq!(busy.header(header::RETRY_AFTER), Some("2"));
    assert_eq!(crud.audit_count("user.avatar_set").await, 0);
    let stored = raw(&crud.h.router, upload()).await;
    assert_eq!(stored.status, StatusCode::OK, "{}", stored.summary());
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn revalidating_with_a_matching_tag_does_not_read_the_picture_bytes() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    upload(&h, bob).await;
    let access = h.sign_in(ada, None).await.access;
    let path = client_path(bob, "");
    for (tag, status) in [
        (format!("\"{VERSION}\""), StatusCode::NOT_MODIFIED),
        ("\"h00000000000000ff\"".to_owned(), StatusCode::OK),
    ] {
        let (reply, statements) = statements_of(fetch(
            &h.router,
            Some(&access),
            &path,
            &[("If-None-Match", &tag)],
        ))
        .await;
        assert_eq!(reply.status, status, "{tag}");
        assert!(reads_a_picture(&statements), "{tag}: {statements:?}");
        assert_eq!(
            selects_picture_bytes(&statements),
            status == StatusCode::OK,
            "{tag}: {statements:?}"
        );
    }
    h.finish().await;
}
