mod admin_support;
mod common;
mod tokens_support;

use admin_support::{
    admin, assert_no_store, assert_problem, demoted, get_session, request, sign_in, unsafe_headers,
};
use axum::Router;
use axum::http::{Method, StatusCode, header};
use axum::routing::get;
use hail_server::admin::{
    ADMIN_PREFIX, Console, ConsoleSettings, METHOD_PATH, POLICY_GROUP_PATH,
    POLICY_GROUP_PREVIEW_PATH, POLICY_USER_PATH, POLICY_USER_PREVIEW_PATH, Permission,
    SESSION_PATH, SIGN_OUT_PATH, USERS_PATH, permissions,
};
use hail_server::api::PROFILE_PATH;
use hail_server::store::admin_roles::{self, AdminRole};
use hail_server::store::auth_methods::{self, DEFAULT_METHOD_ID};
use hail_server::store::groups::{self, GroupSource};
use hail_server::store::sessions;
use time::Duration;
use tokens_support::{Harness, Reply, app_state, code_form, issued, send};
use uuid::Uuid;

async fn call(h: &Harness, permission: &Permission, headers: &[(&str, &str)]) -> Reply {
    let path = permission
        .path
        .replace("{id}", &Uuid::now_v7().to_string())
        .replace("{user_id}", &Uuid::now_v7().to_string());
    send(
        &h.router,
        request(permission.method.clone(), &path, headers),
    )
    .await
}

fn known_id(path: &str, group: Uuid, user: Uuid) -> Option<String> {
    if [POLICY_GROUP_PATH, POLICY_GROUP_PREVIEW_PATH].contains(&path) {
        Some(group.to_string())
    } else if [POLICY_USER_PATH, POLICY_USER_PREVIEW_PATH].contains(&path) {
        Some(user.to_string())
    } else if path == METHOD_PATH {
        Some(DEFAULT_METHOD_ID.to_owned())
    } else {
        None
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn every_admin_route_requires_an_admin_console_session() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let user = demoted(&h, "bob@own.test").await;
    let app = h.sign_in(ada, None).await.access;
    let bearer = format!("Bearer {app}");
    let sales = groups::create(&h.pool, &h.scope, "Sales", GroupSource::Local)
        .await
        .unwrap();
    auth_methods::ensure_default_password_method(&h.pool, &h.scope)
        .await
        .unwrap();
    let routes = permissions();
    assert!(routes.len() >= 46);
    for (method, path) in [
        (Method::PUT, "/api/v1/admin/policies/org"),
        (Method::POST, "/api/v1/admin/policies/users/{id}/preview"),
        (Method::PATCH, "/api/v1/admin/auth-methods/{id}"),
        (Method::PUT, "/api/v1/admin/auth-methods/order"),
    ] {
        assert!(
            routes.iter().any(|p| p.method == method && p.path == path),
            "{method} {path}"
        );
    }
    for permission in &routes {
        assert_eq!(permission.role, AdminRole::Admin, "{}", permission.path);
        let anonymous = call(&h, permission, &unsafe_headers("other=1", None)).await;
        assert_problem(&anonymous, StatusCode::UNAUTHORIZED, "unauthenticated");
        assert_no_store(&anonymous);

        let mut with_bearer = unsafe_headers("other=1", None);
        with_bearer.push(("authorization", &bearer));
        let reply = call(&h, permission, &with_bearer).await;
        assert_problem(&reply, StatusCode::UNAUTHORIZED, "unauthenticated");

        let reply = call(&h, permission, &unsafe_headers(&user, None)).await;
        assert_problem(&reply, StatusCode::FORBIDDEN, "forbidden");
        assert_no_store(&reply);

        let console = sign_in(&h, ada).await;
        if permission.method != Method::GET && permission.method != Method::HEAD {
            let reply = call(&h, permission, &unsafe_headers(&console.cookie, None)).await;
            assert_problem(&reply, StatusCode::FORBIDDEN, "csrf_invalid");
            assert_no_store(&reply);
        }
        let id = known_id(permission.path, sales.id, ada);
        let path = match &id {
            Some(id) => permission.path.replace("{id}", id),
            None => permission.path.to_owned(),
        };
        let reply = send(
            &h.router,
            request(
                permission.method.clone(),
                &path,
                &unsafe_headers(&console.cookie, Some(&console.csrf)),
            ),
        )
        .await;
        let missing = !path.contains('{') && reply.status == StatusCode::NOT_FOUND;
        let without_signin = permission.path.starts_with(USERS_PATH)
            && reply.status == StatusCode::SERVICE_UNAVAILABLE;
        assert!(
            ![
                StatusCode::UNAUTHORIZED,
                StatusCode::FORBIDDEN,
                StatusCode::METHOD_NOT_ALLOWED,
            ]
            .contains(&reply.status)
                && (!reply.status.is_server_error()
                    || reply.status == StatusCode::NOT_IMPLEMENTED
                    || without_signin)
                && !missing,
            "{} {}: {}",
            permission.method,
            path,
            reply.summary()
        );
        if !reply.status.is_success() {
            assert!(reply.body["code"].is_string(), "{}", reply.summary());
        }
        assert_no_store(&reply);
    }
    let unknown = send(
        &h.router,
        request(Method::GET, "/api/v1/admin/nothing", &[]),
    )
    .await;
    assert_problem(&unknown, StatusCode::UNAUTHORIZED, "unauthenticated");
    assert!(unknown.body.get("sign_in_url").is_none());
    let console = sign_in(&h, ada).await;
    let found = send(
        &h.router,
        request(
            Method::GET,
            "/api/v1/admin/nothing",
            &[("cookie", &console.cookie)],
        ),
    )
    .await;
    assert_problem(&found, StatusCode::NOT_FOUND, "not_found");
    let wrong_method = send(&h.router, request(Method::DELETE, SESSION_PATH, &[])).await;
    assert_problem(&wrong_method, StatusCode::UNAUTHORIZED, "unauthenticated");
    for path in [ADMIN_PREFIX, "/api/v1/admin/"] {
        let bare = send(&h.router, request(Method::GET, path, &[])).await;
        assert_problem(&bare, StatusCode::UNAUTHORIZED, "unauthenticated");
        assert_no_store(&bare);
        let bare = send(
            &h.router,
            request(Method::GET, path, &[("cookie", &console.cookie)]),
        )
        .await;
        assert_problem(&bare, StatusCode::NOT_FOUND, "not_found");
        assert_no_store(&bare);
    }
    h.finish().await;
}

async fn answered() -> &'static str {
    "answered"
}

#[test]
fn the_route_table_and_the_openapi_document_name_the_same_admin_routes() {
    let document = serde_json::to_value(hail_proto::schema::openapi_document()).unwrap();
    let mut routed = std::collections::BTreeSet::new();
    for permission in permissions() {
        let method = permission.method.as_str().to_lowercase();
        assert!(
            routed.insert((method.clone(), permission.path.to_owned())),
            "{method} {} is in the route table twice",
            permission.path
        );
        let operation = &document["paths"][permission.path][&method];
        assert!(operation.is_object(), "{method} {}", permission.path);
        assert_eq!(
            operation["security"],
            serde_json::json!([{ "console": [] }]),
            "{method} {}",
            permission.path
        );
    }
    let mut documented = std::collections::BTreeSet::new();
    for (path, operations) in document["paths"].as_object().unwrap() {
        if !path.starts_with(ADMIN_PREFIX) {
            continue;
        }
        for method in operations.as_object().unwrap().keys() {
            if ["get", "put", "post", "delete", "patch"].contains(&method.as_str()) {
                documented.insert((method.clone(), path.clone()));
            }
        }
    }
    let unrouted: Vec<_> = documented.difference(&routed).collect();
    assert!(
        unrouted.is_empty(),
        "documented admin routes missing from the route table: {unrouted:?}"
    );
    assert!(routed.len() >= 46, "only {} admin routes", routed.len());
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn routes_below_the_admin_prefix_are_guarded_whoever_registers_them() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let user = demoted(&h, "bob@own.test").await;
    let path = "/api/v1/admin/foreign";
    let foreign = Router::new()
        .route(path, get(answered).post(answered))
        .route("/api/v1/administrators", get(answered));
    let router = Console::new(
        h.tokens.clone(),
        &app_state(h.pool.clone()).discovery,
        ConsoleSettings::default(),
    )
    .guard(foreign);

    let anonymous = send(&router, request(Method::GET, path, &[])).await;
    assert_problem(&anonymous, StatusCode::UNAUTHORIZED, "unauthenticated");
    assert_no_store(&anonymous);
    let reply = send(&router, request(Method::GET, path, &[("cookie", &user)])).await;
    assert_problem(&reply, StatusCode::FORBIDDEN, "forbidden");

    let console = sign_in(&h, ada).await;
    let reply = send(
        &router,
        request(Method::POST, path, &unsafe_headers(&console.cookie, None)),
    )
    .await;
    assert_problem(&reply, StatusCode::FORBIDDEN, "csrf_invalid");
    for method in [Method::GET, Method::POST] {
        let reply = send(
            &router,
            request(
                method,
                path,
                &unsafe_headers(&console.cookie, Some(&console.csrf)),
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
        assert_eq!(reply.raw(), "answered");
        assert_no_store(&reply);
    }
    let outside = send(&router, request(Method::GET, "/api/v1/administrators", &[])).await;
    assert_eq!(outside.status, StatusCode::OK, "{}", outside.summary());
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn session_user_and_role_are_checked_again_on_every_request() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;

    admin_roles::revoke(&h.pool, &h.scope, ada, AdminRole::Admin)
        .await
        .unwrap();
    assert_problem(
        &get_session(&h, &console.cookie).await,
        StatusCode::FORBIDDEN,
        "forbidden",
    );
    admin_roles::grant(&h.pool, &h.scope, ada, AdminRole::Admin)
        .await
        .unwrap();
    assert_eq!(
        get_session(&h, &console.cookie).await.status,
        StatusCode::OK
    );

    sqlx::query("update app_user set status = 'disabled' where id = $1")
        .bind(ada)
        .execute(&h.pool)
        .await
        .unwrap();
    assert_problem(
        &get_session(&h, &console.cookie).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    );
    sqlx::query("update app_user set status = 'active' where id = $1")
        .bind(ada)
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(
        get_session(&h, &console.cookie).await.status,
        StatusCode::OK
    );

    let session: Uuid = sqlx::query_scalar(
        "select id from session where console_secret_hash is not null and revoked_at is null",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    sessions::revoke(&h.pool, &h.scope, session).await.unwrap();
    assert_problem(
        &get_session(&h, &console.cookie).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    );

    let console = sign_in(&h, ada).await;
    h.clock.advance(Duration::hours(8));
    assert_problem(
        &get_session(&h, &console.cookie).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_console_secret_on_an_app_session_row_is_refused() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    h.sign_in(ada, None).await;
    let (app, device): (Uuid, Uuid) =
        sqlx::query_as("select id, device_id from session where device_id is not null")
            .fetch_one(&h.pool)
            .await
            .unwrap();
    sessions::revoke(&h.pool, &h.scope, app).await.unwrap();
    let console = sign_in(&h, ada).await;
    sqlx::query("alter table session drop constraint session_console_secret_check")
        .execute(&h.pool)
        .await
        .unwrap();
    let moved = sqlx::query(
        "update session set client_id = 'hail-desktop', device_id = $1 \
         where console_secret_hash is not null",
    )
    .bind(device)
    .execute(&h.pool)
    .await
    .unwrap();
    assert_eq!(moved.rows_affected(), 1);
    assert_problem(
        &get_session(&h, &console.cookie).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    );
    sqlx::query(
        "update session set client_id = 'hail-console', device_id = null \
         where console_secret_hash is not null",
    )
    .execute(&h.pool)
    .await
    .unwrap();
    assert_eq!(
        get_session(&h, &console.cookie).await.status,
        StatusCode::OK
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sign_out_ends_the_console_session_and_clears_the_cookie() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let other = sign_in(&h, ada).await;
    let reply = send(
        &h.router,
        request(
            Method::POST,
            SIGN_OUT_PATH,
            &unsafe_headers(&console.cookie, Some(&console.csrf)),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    assert_no_store(&reply);
    let cleared = admin_support::set_cookie(&reply, "__Host-hail-console").unwrap();
    assert!(cleared.starts_with("__Host-hail-console=;"), "{cleared}");
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    assert_problem(
        &get_session(&h, &console.cookie).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    );
    assert_eq!(get_session(&h, &other.cookie).await.status, StatusCode::OK);
    let audit = h.audit_text().await;
    assert_eq!(audit.matches("console_sign_out").count(), 1, "{audit}");
    assert!(!audit.contains(console.secret()));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn console_sessions_and_app_tokens_never_cross() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let console = sign_in(&h, ada).await;
    let app = h.sign_in(ada, None).await.access;

    let profile = send(
        &h.router,
        request(Method::GET, PROFILE_PATH, &[("cookie", &console.cookie)]),
    )
    .await;
    assert_eq!(profile.status, StatusCode::UNAUTHORIZED);
    assert_eq!(profile.headers[header::WWW_AUTHENTICATE], "Bearer");
    let as_bearer = format!("Bearer {}", console.secret());
    let profile = send(
        &h.router,
        request(
            Method::GET,
            PROFILE_PATH,
            &[("authorization", &as_bearer), ("cookie", &console.cookie)],
        ),
    )
    .await;
    assert_eq!(profile.status, StatusCode::UNAUTHORIZED);
    assert_eq!(profile.body["code"], "invalid_token");

    let bearer = format!("Bearer {app}");
    let both = send(
        &h.router,
        request(
            Method::GET,
            SESSION_PATH,
            &[("cookie", &console.cookie), ("authorization", &bearer)],
        ),
    )
    .await;
    assert_problem(&both, StatusCode::UNAUTHORIZED, "unauthenticated");

    let (code, verifier) = h.code(ada, "hail-console", None, None).await;
    let token = h
        .post(
            "/oauth/token",
            &code_form("hail-console", &code, &verifier, None),
            None,
        )
        .await;
    let console_bearer = format!("Bearer {}", issued(&token).access);
    let reply = send(
        &h.router,
        request(
            Method::GET,
            SESSION_PATH,
            &[("authorization", &console_bearer)],
        ),
    )
    .await;
    assert_problem(&reply, StatusCode::UNAUTHORIZED, "unauthenticated");
    h.finish().await;
}
