mod authorize_support;
mod common;
mod signin_support;
mod tokens_support;

use authorize_support::*;
use axum::http::{StatusCode, header};
use signin_support::{PASSWORD, SigninHarness, assert_oauth_error, next_form};
use tokens_support::{
    DESKTOP_CLIENT, assert_invalid_grant, code_form, form_request, send, verifier,
};

async fn exchange(
    harness: &SigninHarness,
    client: &str,
    code: &hail_proto::Secret,
    verifier: &str,
    redirect: Option<&str>,
) -> tokens_support::Reply {
    let header = (client == "hail-desktop").then_some(DESKTOP_CLIENT);
    let form = code_form(client, code, verifier, redirect);
    send(&harness.router, form_request("/oauth/token", &form, header)).await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_desktop_client_and_the_console_sign_in_through_the_browser() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let policy = opened.reply.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(policy.contains("form-action 'self' http://127.0.0.1:53124;"));
    assert!(!opened.reply.raw().contains("<script"));
    let reply = submit(
        &harness,
        &opened.page,
        &[("username", "Ada@Example.com"), ("password", PASSWORD)],
    )
    .await;
    let code = returned_code(&reply, DESKTOP_REDIRECT);
    let tokens = exchange(
        &harness,
        "hail-desktop",
        &code,
        &opened.verifier,
        Some(DESKTOP_REDIRECT),
    )
    .await;
    assert_eq!(tokens.status, StatusCode::OK, "{}", tokens.summary());
    let issued = tokens_support::issued(&tokens);
    assert_eq!(harness.device(&issued.access).await.status, StatusCode::OK);

    let device = issued.device_id.clone().unwrap();
    let verifier = verifier();
    let query = authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier);
    let again = get(&harness, &format!("{query}&device_id={device}"), None).await;
    assert_page(&again, 200);
    let reply = submit(
        &harness,
        &page_of(&again),
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    let code = returned_code(&reply, DESKTOP_REDIRECT);
    let tokens = exchange(
        &harness,
        "hail-desktop",
        &code,
        &verifier,
        Some(DESKTOP_REDIRECT),
    )
    .await;
    assert_eq!(tokens_support::issued(&tokens).device_id, Some(device));

    let console = open(&harness, "hail-console", CONSOLE_REDIRECT).await;
    assert!(
        console
            .reply
            .raw()
            .contains("Continue to Hail admin console")
    );
    let reply = submit(
        &harness,
        &console.page,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    let code = returned_code(&reply, CONSOLE_REDIRECT);
    let tokens = exchange(
        &harness,
        "hail-console",
        &code,
        &console.verifier,
        Some(CONSOLE_REDIRECT),
    )
    .await;
    assert_eq!(tokens.status, StatusCode::OK, "{}", tokens.summary());
    assert!(tokens.body.get("device_id").is_none());
    assert_eq!(harness.audit("sign_in_succeeded").await.len(), 3);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn foreign_redirect_uris_get_a_page_and_never_a_redirect() {
    let harness = SigninHarness::new().await;
    let verifier = verifier();
    let challenge = hail_server::tokens::codes::s256_challenge(&verifier);
    let cases = [
        ("hail-desktop", "http://evil.example:53124/cb"),
        ("hail-desktop", "http://localhost:53124/cb"),
        ("hail-desktop", "http://127.0.0.1:53124/elsewhere"),
        ("hail-desktop", "https://evil.example/cb"),
        ("hail-console", "https://evil.example/console/callback"),
        ("hail-console", DESKTOP_REDIRECT),
        ("hail-ios", "evil:/oauth/callback"),
        ("hail-cli", DESKTOP_REDIRECT),
        ("hail-tv", DESKTOP_REDIRECT),
    ];
    for (client, redirect) in cases {
        let reply = get(
            &harness,
            &authorize_query(client, redirect, &verifier),
            None,
        )
        .await;
        assert_page(&reply, 400);
        assert!(!reply.raw().contains("evil"), "{client} {redirect}");
    }
    let broken = [
        encode(&[
            ("client_id", "hail-desktop"),
            ("code_challenge", &challenge),
        ]),
        encode(&[("redirect_uri", DESKTOP_REDIRECT), ("state", STATE)]),
        format!(
            "{}&redirect_uri=http%3A%2F%2F127.0.0.1%3A1%2Fcb",
            authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier)
        ),
        format!(
            "{}&client_id=hail-console",
            authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier)
        ),
    ];
    for query in broken {
        assert_page(&get(&harness, &query, None).await, 400);
    }
    assert_eq!(sessions(&harness).await, 0);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn errors_after_the_redirect_check_go_back_with_the_state() {
    let harness = SigninHarness::new().await;
    let verifier = verifier();
    let valid = authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier);
    let without = |name: &str| {
        valid
            .split('&')
            .filter(|pair| !pair.starts_with(&format!("{name}=")))
            .collect::<Vec<_>>()
            .join("&")
    };
    let cases = [
        (without("code_challenge"), "invalid_request"),
        (without("code_challenge_method"), "invalid_request"),
        (
            valid.replace("code_challenge_method=S256", "code_challenge_method=plain"),
            "invalid_request",
        ),
        (
            format!("{}&code_challenge={verifier}", without("code_challenge")),
            "invalid_request",
        ),
        (
            valid.replace("response_type=code", "response_type=token"),
            "unsupported_response_type",
        ),
        (without("response_type"), "invalid_request"),
        (
            valid.replace("method=local", "method=nowhere"),
            "invalid_request",
        ),
        (format!("{valid}&method=local"), "invalid_request"),
        (
            format!("{valid}&device_id=a&device_id=b"),
            "invalid_request",
        ),
    ];
    for (query, error) in cases {
        let reply = get(&harness, &query, None).await;
        let params = returned_error(&reply, StatusCode::FOUND, error);
        assert_eq!(params["state"], STATE, "{query}");
        assert_eq!(params["iss"], tokens_support::ISSUER);
    }
    let stateless = get(&harness, &without("state"), None).await;
    let params = returned_error(&stateless, StatusCode::FOUND, "invalid_request");
    assert!(!params.contains_key("state"));
    assert_eq!(sessions(&harness).await, 0);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_code_works_once_and_only_with_its_redirect_uri() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let reply = submit(
        &harness,
        &opened.page,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    let code = returned_code(&reply, DESKTOP_REDIRECT);
    let other = "http://127.0.0.1:53125/cb";
    for redirect in [None, Some(other)] {
        let refused = exchange(&harness, "hail-desktop", &code, &opened.verifier, redirect).await;
        assert_invalid_grant(&refused);
    }
    let refused = exchange(
        &harness,
        "hail-desktop",
        &code,
        &verifier(),
        Some(DESKTOP_REDIRECT),
    )
    .await;
    assert_invalid_grant(&refused);
    let tokens = exchange(
        &harness,
        "hail-desktop",
        &code,
        &opened.verifier,
        Some(DESKTOP_REDIRECT),
    )
    .await;
    assert_eq!(tokens.status, StatusCode::OK, "{}", tokens.summary());
    let issued = tokens_support::issued(&tokens);
    let again = exchange(
        &harness,
        "hail-desktop",
        &code,
        &opened.verifier,
        Some(DESKTOP_REDIRECT),
    )
    .await;
    assert_invalid_grant(&again);
    assert_eq!(
        harness.device(&issued.access).await.status,
        StatusCode::UNAUTHORIZED
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_form_needs_its_one_time_csrf_token_from_the_same_origin() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let page = &opened.page;
    let credentials = [("username", "ada@example.com"), ("password", PASSWORD)];
    let forged = Page {
        csrf: verifier()[..43].to_owned(),
        ..page_of(&opened.reply)
    };
    let missing = Page {
        csrf: String::new(),
        ..page_of(&opened.reply)
    };
    assert_page(&submit(&harness, &forged, &credentials).await, 403);
    assert_page(&submit(&harness, &missing, &credentials).await, 403);
    for headers in [
        [("sec-fetch-site", "cross-site")],
        [("origin", "https://evil.example")],
    ] {
        assert_page(
            &post(&harness, &form(page, &credentials), &headers, None).await,
            403,
        );
    }
    let wrong = submit(
        &harness,
        page,
        &[("username", "ada@example.com"), ("password", "nope")],
    )
    .await;
    assert_page(&wrong, 200);
    assert!(wrong.raw().contains("The email or password is incorrect."));
    let next = page_of(&wrong);
    assert_ne!(next.csrf, page.csrf);
    assert_eq!(next.session, page.session);
    assert_page(&submit(&harness, page, &credentials).await, 403);
    let same_origin = [
        ("sec-fetch-site", "same-origin"),
        ("origin", "https://hail.example.com"),
    ];
    let reply = post(&harness, &form(&next, &credentials), &same_origin, None).await;
    returned_code(&reply, DESKTOP_REDIRECT);
    assert_page(&submit(&harness, &next, &credentials).await, 400);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn browser_and_challenge_sessions_cannot_be_swapped() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let form = next_form(
        "hail-desktop",
        &opened.page.session,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    );
    assert_oauth_error(
        &harness.post(&form, Some(DESKTOP_CLIENT)).await,
        400,
        "invalid_request",
    );
    let started = harness.start().await;
    let page = Page {
        session: started.session.clone(),
        ..page_of(&opened.reply)
    };
    let reply = submit(
        &harness,
        &page,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    assert_page(&reply, 400);
    assert_eq!(harness.audit("sign_in_succeeded").await.len(), 0);
    harness.finish().await;
}
