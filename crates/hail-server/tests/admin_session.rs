mod admin_support;
mod common;
mod tokens_support;

use admin_support::{
    CALLBACK_URL, ORIGIN, admin, assert_no_store, assert_problem, callback, console_code,
    get_session, live_console_sessions, request, set_cookie, sign_in, start, unsafe_headers,
};
use axum::http::{Method, StatusCode, header};
use hail_server::admin::{DEFAULT_COOKIE_NAME, SIGN_IN_COOKIE_NAME, SIGN_OUT_PATH};
use hail_server::store::admin_roles::{self, AdminRole};
use tokens_support::{Harness, send};

async fn sign_out(h: &Harness, headers: &[(&str, &str)]) -> tokens_support::Reply {
    send(&h.router, request(Method::POST, SIGN_OUT_PATH, headers)).await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn unsafe_requests_need_this_sessions_token_and_a_same_origin_request() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let first = sign_in(&h, ada).await;
    let second = sign_in(&h, ada).await;
    assert_ne!(first.csrf, second.csrf);
    assert_eq!(
        get_session(&h, &first.cookie).await.body["csrf_token"],
        first.csrf.as_str()
    );

    let cookie = ("cookie", first.cookie.as_str());
    let token = ("x-csrf-token", first.csrf.as_str());
    let origin = ("origin", ORIGIN);
    let refused: [Vec<(&str, &str)>; 7] = [
        unsafe_headers(&first.cookie, None),
        unsafe_headers(&first.cookie, Some("wrong")),
        unsafe_headers(&first.cookie, Some(&second.csrf)),
        vec![cookie, token],
        vec![cookie, token, ("origin", "https://evil.example")],
        vec![cookie, token, origin, ("sec-fetch-site", "cross-site")],
        vec![cookie, token, origin, ("sec-fetch-site", "same-site")],
    ];
    for headers in refused {
        let reply = sign_out(&h, &headers).await;
        assert_problem(&reply, StatusCode::FORBIDDEN, "csrf_invalid");
        assert_no_store(&reply);
    }
    assert_eq!(live_console_sessions(&h).await, 2);
    assert_eq!(get_session(&h, &first.cookie).await.status, StatusCode::OK);

    let reply = sign_out(&h, &[cookie, token, origin]).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.summary());
    assert_eq!(live_console_sessions(&h).await, 1);
    let stale = sign_out(&h, &unsafe_headers(&second.cookie, Some(&first.csrf))).await;
    assert_problem(&stale, StatusCode::FORBIDDEN, "csrf_invalid");
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_callback_sets_a_host_only_strict_cookie_and_returns_to_the_console() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;
    let anonymous = get_session(&h, "").await;
    assert_problem(&anonymous, StatusCode::UNAUTHORIZED, "unauthenticated");
    assert_eq!(
        anonymous.body["sign_in_url"],
        "https://hail.example.com/console/sign-in"
    );

    let reply = send(
        &h.router,
        request(
            Method::GET,
            "/console/sign-in",
            &[
                ("host", "evil.example"),
                ("x-forwarded-host", "evil.example"),
            ],
        ),
    )
    .await;
    assert_no_store(&reply);
    let location = reply.headers[header::LOCATION].to_str().unwrap();
    assert!(location.starts_with("/oauth/authorize?"), "{location}");
    for part in [
        "response_type=code",
        "client_id=hail-console",
        "method=local",
        "code_challenge_method=S256",
        "redirect_uri=https%3A%2F%2Fhail.example.com%2Fconsole%2Fcallback",
    ] {
        assert!(location.contains(part), "{part}");
    }
    let pending = set_cookie(&reply, SIGN_IN_COOKIE_NAME).unwrap();
    assert!(
        pending.ends_with("; Max-Age=600; Path=/; Secure; HttpOnly; SameSite=Lax"),
        "{pending}"
    );

    let pending = start(&h).await;
    assert_eq!(pending.redirect_uri, CALLBACK_URL);
    let code = console_code(&h, ada, &pending).await;
    let reply = callback(&h, &pending, &code, &pending.state).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.summary());
    assert_eq!(reply.headers[header::LOCATION], "/console/");
    assert_no_store(&reply);
    let session = set_cookie(&reply, DEFAULT_COOKIE_NAME).unwrap();
    assert!(
        session.starts_with("__Host-"),
        "attributes of the session cookie"
    );
    assert!(
        session.ends_with("; Max-Age=28800; Path=/; Secure; HttpOnly; SameSite=Strict"),
        "attributes of the session cookie"
    );
    assert!(!session.to_ascii_lowercase().contains("domain="));
    let cleared = set_cookie(&reply, SIGN_IN_COOKIE_NAME).unwrap();
    assert!(cleared.contains("=; Max-Age=0;"), "{cleared}");

    let cookie = session.split(';').next().unwrap();
    let shown = get_session(&h, cookie).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_no_store(&shown);
    assert_eq!(shown.body["admin"]["email"], "ada@own.test");
    assert_eq!(shown.body["admin"]["id"], ada.to_string());
    assert_eq!(shown.body["admin"]["roles"], serde_json::json!(["admin"]));
    assert_eq!(shown.body["dev_mode"], false);
    assert_eq!(shown.body["server"]["address"], "hail.example.com");
    assert_eq!(shown.body["csrf_token"].as_str().unwrap().len(), 43);
    let audit = h.audit_text().await;
    assert_eq!(audit.matches("console_session_created").count(), 1);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_callback_refuses_foreign_state_missing_sign_in_app_codes_and_reuse() {
    let h = Harness::new(4).await;
    let ada = admin(&h, "ada@own.test").await;

    let pending = start(&h).await;
    let other = start(&h).await;
    let code = console_code(&h, ada, &pending).await;
    let reply = callback(&h, &pending, &code, &other.state).await;
    assert_problem(&reply, StatusCode::BAD_REQUEST, "sign_in_failed");
    assert!(set_cookie(&reply, DEFAULT_COOKIE_NAME).is_none());
    let path = format!("/console/callback?code={code}&state={}", pending.state);
    let reply = send(&h.router, request(Method::GET, &path, &[])).await;
    assert_problem(&reply, StatusCode::BAD_REQUEST, "sign_in_failed");
    assert_no_store(&reply);
    let (app_code, _) = h.code(ada, "hail-desktop", None, Some(CALLBACK_URL)).await;
    let reply = callback(&h, &pending, app_code.expose(), &pending.state).await;
    assert_problem(&reply, StatusCode::BAD_REQUEST, "sign_in_failed");
    assert_eq!(live_console_sessions(&h).await, 0);
    let path = format!("/console/callback?code={code}&state={}", pending.state);
    let head = send(
        &h.router,
        request(Method::HEAD, &path, &[("cookie", &pending.cookie)]),
    )
    .await;
    assert_eq!(head.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(head.headers[header::ALLOW], "GET");
    assert!(set_cookie(&head, DEFAULT_COOKIE_NAME).is_none());
    assert_eq!(live_console_sessions(&h).await, 0);

    let reply = callback(&h, &pending, &code, &pending.state).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.summary());
    let cookie = set_cookie(&reply, DEFAULT_COOKIE_NAME).unwrap();
    let cookie = cookie.split(';').next().unwrap();
    assert_eq!(get_session(&h, cookie).await.status, StatusCode::OK);
    let replay = callback(&h, &pending, &code, &pending.state).await;
    assert_problem(&replay, StatusCode::BAD_REQUEST, "sign_in_failed");
    assert_problem(
        &get_session(&h, cookie).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    );
    assert_eq!(live_console_sessions(&h).await, 0);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_user_without_the_admin_role_gets_no_console_session() {
    let h = Harness::new(4).await;
    let bob = h.user("bob@own.test").await;
    let pending = start(&h).await;
    let unknown = callback(&h, &pending, "not-a-code", &pending.state).await;
    let code = console_code(&h, bob, &pending).await;
    let reply = callback(&h, &pending, &code, &pending.state).await;
    assert_problem(&reply, StatusCode::BAD_REQUEST, "sign_in_failed");
    assert!(set_cookie(&reply, DEFAULT_COOKIE_NAME).is_none());
    let mut body = reply.body.clone();
    let mut expected = unknown.body.clone();
    body.as_object_mut().unwrap().remove("request_id");
    expected.as_object_mut().unwrap().remove("request_id");
    assert_eq!(body, expected);
    assert_eq!(live_console_sessions(&h).await, 0);

    let failed: Vec<(String, Option<String>, serde_json::Value)> = sqlx::query_as(
        "select actor, target, details from audit_event where action = 'sign_in_failed'",
    )
    .fetch_all(&h.pool)
    .await
    .unwrap();
    let user = format!("user:{bob}");
    assert_eq!(
        failed,
        [(
            user.clone(),
            Some(user),
            serde_json::json!({ "client_id": "hail-console" })
        )]
    );

    admin_roles::grant(&h.pool, &h.scope, bob, AdminRole::Admin)
        .await
        .unwrap();
    let replay = callback(&h, &pending, &code, &pending.state).await;
    assert_problem(&replay, StatusCode::BAD_REQUEST, "sign_in_failed");
    assert_eq!(live_console_sessions(&h).await, 0);
    h.finish().await;
}
