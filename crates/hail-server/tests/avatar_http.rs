mod avatar_support;
mod common;
mod isolation_support;
mod tokens_support;

use avatar_support::{
    CURRENT, Raw, STALE, assert_missing, assert_picture, assert_refused, client_path, raw,
};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use hail_server::api::{AvatarApi, AvatarSettings, avatar_router};
use hail_server::store::avatars::{self, NewUpload};
use hail_server::store::users::{self, UserStatus};
use isolation_support::foreign_organisation;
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
    assert_missing(&none);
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
    assert_missing(&fetch(&h.router, Some(&access), &path, &[]).await);
    set_status(&h, bob, UserStatus::Active).await;
    assert_picture(
        &fetch(&h.router, Some(&access), &path, &[]).await,
        CURRENT,
        VERSION,
    );

    let stranger = client_path(foreign.user, "?v=h0000000000000009");
    assert_missing(&fetch(&h.router, Some(&access), &stranger, &[]).await);
    for malformed in [
        "/api/v1/users/not-a-user/avatar".to_owned(),
        format!("/api/v1/users/{}/avatar", bob.simple()),
        format!("/api/v1/users/{}/avatar", Uuid::now_v7()),
    ] {
        assert_missing(&fetch(&h.router, Some(&access), &malformed, &[]).await);
    }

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
