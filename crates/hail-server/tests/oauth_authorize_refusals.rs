mod authorize_support;
mod common;
mod signin_support;
mod tokens_support;

use authorize_support::*;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_server::oauth::authorize::IOS_REDIRECT_URI;
use hail_server::store::users;
use signin_support::{PASSWORD, SigninHarness};
use tokens_support::{ISSUER, Reply, send, verifier};

const IPV6_REDIRECT: &str = "http://[::1]:53124/cb";
const GUESS: &str = "guessing-7d1e0";

fn refused(reply: &Reply, status: StatusCode, error: &str) -> String {
    let (base, params) = location(reply, status);
    assert_eq!(base, DESKTOP_REDIRECT);
    assert_eq!(params["error"], error, "{params:?}");
    assert_eq!(params["state"], STATE);
    assert_eq!(params["iss"], ISSUER);
    assert!(!params.contains_key("code"));
    params["error_description"].clone()
}

async fn bare(harness: &SigninHarness, method: Method, uri: &str) -> Reply {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    send(&harness.router, request).await
}

async fn alter(harness: &SigninHarness, statement: &'static str) {
    sqlx::query(statement).execute(&harness.pool).await.unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_disabled_account_and_too_many_failures_go_back_as_access_denied() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    harness.user("bob@example.com", Some(PASSWORD), false).await;
    users::disable(&harness.pool, &harness.scope, ada)
        .await
        .unwrap();
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let wrong = submit(
        &harness,
        &opened.page,
        &[("username", "ada@example.com"), ("password", GUESS)],
    )
    .await;
    assert_page(&wrong, 200);
    let right = submit(
        &harness,
        &page_of(&wrong),
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    let disabled = refused(&right, StatusCode::SEE_OTHER, "access_denied");
    assert!(disabled.contains("disabled"), "{disabled}");

    let mut page = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await.page;
    for _ in 1..5 {
        let wrong = submit(
            &harness,
            &page,
            &[("username", "bob@example.com"), ("password", GUESS)],
        )
        .await;
        assert_page(&wrong, 200);
        page = page_of(&wrong);
    }
    let last = submit(
        &harness,
        &page,
        &[("username", "bob@example.com"), ("password", GUESS)],
    )
    .await;
    let ended = refused(&last, StatusCode::SEE_OTHER, "access_denied");
    assert!(ended.contains("session ended"), "{ended}");
    assert_eq!(harness.audit("sign_in_succeeded").await.len(), 0);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_page_answers_only_its_own_client_and_single_valued_fields() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let credentials = [("username", "ada@example.com"), ("password", PASSWORD)];
    let foreign = Page {
        client: "hail-console".to_owned(),
        ..page_of(&opened.reply)
    };
    let refused = submit(&harness, &foreign, &credentials).await;
    assert_page(&refused, 400);
    let valid = form(&opened.page, &credentials);
    for repeated in [
        format!("{valid}&csrf_token=x"),
        format!("{valid}&username=bob%40example.com"),
    ] {
        assert_page(&post(&harness, &repeated, &[], None).await, 400);
    }
    returned_code(
        &submit(&harness, &opened.page, &credentials).await,
        DESKTOP_REDIRECT,
    );
    assert_eq!(harness.audit("sign_in_succeeded").await.len(), 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn server_failures_after_the_redirect_check_go_back_to_the_app() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    alter(
        &harness,
        "alter table auth_method rename to auth_method_gone",
    )
    .await;
    let query = authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier());
    let started = get(&harness, &query, None).await;
    refused(&started, StatusCode::FOUND, "server_error");
    let answered = submit(
        &harness,
        &opened.page,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    refused(&answered, StatusCode::SEE_OTHER, "server_error");
    alter(
        &harness,
        "alter table auth_method_gone rename to auth_method",
    )
    .await;
    assert_eq!(sessions(&harness).await, 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn ipv6_loopback_and_ios_redirects_reach_a_code() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    for (client, redirect, action) in [
        ("hail-desktop", IPV6_REDIRECT, "form-action 'self' http:;"),
        (
            "hail-ios",
            IOS_REDIRECT_URI,
            "form-action 'self' dev.globalart.hail:;",
        ),
    ] {
        let opened = open(&harness, client, redirect).await;
        let policy = opened.reply.headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(policy.contains(action), "{policy}");
        let reply = submit(
            &harness,
            &opened.page,
            &[("username", "ada@example.com"), ("password", PASSWORD)],
        )
        .await;
        returned_code(&reply, redirect);
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn head_creates_no_session_and_other_methods_are_secured() {
    let harness = SigninHarness::new().await;
    let query = authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier());
    let uri = format!("{AUTHORIZE_PATH}?{query}");
    let head = bare(&harness, Method::HEAD, &uri).await;
    assert_page(&head, 200);
    assert_eq!(sessions(&harness).await, 0);
    for method in [Method::PUT, Method::DELETE] {
        let reply = bare(&harness, method, &uri).await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_secured(&reply);
    }
    harness.finish().await;
}
