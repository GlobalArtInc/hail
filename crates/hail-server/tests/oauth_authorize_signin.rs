mod authorize_support;
mod common;
mod signin_support;
mod tokens_support;

use std::io::{self, Write};
use std::sync::Mutex;

use authorize_support::*;
use axum::http::{StatusCode, header};
use signin_support::{Options, PASSWORD, SigninHarness, assert_step, fail};
use tracing::level_filters::LevelFilter;

const PEER: &str = "198.51.100.7:40000";
const NEW_PASSWORD: &str = "a much better secret";
const GUESS: &str = "guessing-7d1e0";

static LOGS: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Sink;

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOGS.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn without_tokens(reply: &tokens_support::Reply) -> String {
    let page = page_of(reply);
    reply
        .raw()
        .replace(&page.session, "")
        .replace(&page.csrf, "")
}

async fn credentials_from(
    harness: &SigninHarness,
    page: &Page,
    username: &str,
    password: &str,
) -> tokens_support::Reply {
    let form = form(page, &[("username", username), ("password", password)]);
    post(harness, &form, &[], Some(PEER)).await
}

async fn open_from(harness: &SigninHarness) -> Page {
    let query = authorize_query(
        "hail-desktop",
        DESKTOP_REDIRECT,
        &tokens_support::verifier(),
    );
    let reply = get(harness, &query, Some(PEER)).await;
    assert_page(&reply, 200);
    page_of(&reply)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn wrong_passwords_and_unknown_names_get_the_same_page() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let wrong = submit(
        &harness,
        &open(&harness, "hail-desktop", DESKTOP_REDIRECT).await.page,
        &[("username", "ada@example.com"), ("password", GUESS)],
    )
    .await;
    let unknown = submit(
        &harness,
        &open(&harness, "hail-desktop", DESKTOP_REDIRECT).await.page,
        &[("username", "nobody@example.com"), ("password", GUESS)],
    )
    .await;
    assert_page(&wrong, 200);
    assert_page(&unknown, 200);
    assert!(wrong.raw().contains("value=\"ada@example.com\""));
    assert!(!wrong.raw().contains(GUESS));
    assert_eq!(
        without_tokens(&wrong).replace("ada@example.com", "nobody@example.com"),
        without_tokens(&unknown)
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn page_failures_share_the_per_address_challenge_limit() {
    let harness = SigninHarness::with(Options {
        challenge_failures: 3,
        ..Options::default()
    })
    .await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let reply = harness.attempt_from("ada@example.com", GUESS, PEER).await;
    assert_step(&reply, "credentials", Some("invalid_credentials"));
    let page = open_from(&harness).await;
    let wrong = credentials_from(&harness, &page, "ada@example.com", GUESS).await;
    assert_page(&wrong, 200);
    let wrong = credentials_from(&harness, &page_of(&wrong), "ada@example.com", GUESS).await;
    assert_page(&wrong, 200);
    let query = authorize_query(
        "hail-desktop",
        DESKTOP_REDIRECT,
        &tokens_support::verifier(),
    );
    let limited = get(&harness, &query, Some(PEER)).await;
    assert_page(&limited, 429);
    assert!(limited.headers.contains_key(header::RETRY_AFTER));
    let limited = credentials_from(&harness, &page_of(&wrong), "ada@example.com", PASSWORD).await;
    assert_page(&limited, 429);
    assert_eq!(
        harness.post_from("", PEER).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_page(&get(&harness, &query, Some("203.0.113.9:1")).await, 200);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_name_paused_by_challenge_failures_stays_paused_on_the_page() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10, PEER).await;
    let page = open_from(&harness).await;
    let reply = credentials_from(&harness, &page, "ada@example.com", PASSWORD).await;
    assert_page(&reply, 200);
    assert!(reply.raw().contains("The email or password is incorrect."));
    assert_eq!(harness.audit("sign_in_succeeded").await.len(), 0);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_forced_password_change_happens_on_the_page_before_any_code() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), true).await;
    let opened = open(&harness, "hail-console", CONSOLE_REDIRECT).await;
    let reply = submit(
        &harness,
        &opened.page,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    assert_page(&reply, 200);
    assert!(reply.raw().contains("Choose a new password to continue."));
    assert_eq!(
        reply.raw().matches("autocomplete=\"new-password\"").count(),
        2
    );
    let mismatch = submit(
        &harness,
        &page_of(&reply),
        &[("new_password", NEW_PASSWORD), ("confirm_password", GUESS)],
    )
    .await;
    assert_page(&mismatch, 200);
    assert!(mismatch.raw().contains("The new passwords do not match."));
    let changed = submit(
        &harness,
        &page_of(&mismatch),
        &[
            ("new_password", NEW_PASSWORD),
            ("confirm_password", NEW_PASSWORD),
        ],
    )
    .await;
    returned_code(&changed, CONSOLE_REDIRECT);
    assert_eq!(harness.audit("password_changed").await.len(), 1);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn page_sign_ins_never_log_passwords_tokens_or_codes() {
    tracing_subscriber::fmt()
        .with_writer(|| Sink)
        .with_ansi(false)
        .with_max_level(LevelFilter::TRACE)
        .init();
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), true).await;
    let opened = open(&harness, "hail-desktop", DESKTOP_REDIRECT).await;
    let mut secrets = vec![
        PASSWORD.to_owned(),
        NEW_PASSWORD.to_owned(),
        GUESS.to_owned(),
        opened.page.session.clone(),
        opened.page.csrf.clone(),
    ];
    let wrong = submit(
        &harness,
        &opened.page,
        &[("username", "ada@example.com"), ("password", GUESS)],
    )
    .await;
    let step = submit(
        &harness,
        &page_of(&wrong),
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    )
    .await;
    secrets.push(page_of(&wrong).csrf);
    secrets.push(page_of(&step).csrf);
    let changed = submit(
        &harness,
        &page_of(&step),
        &[
            ("new_password", NEW_PASSWORD),
            ("confirm_password", NEW_PASSWORD),
        ],
    )
    .await;
    let code = returned_code(&changed, DESKTOP_REDIRECT);
    secrets.push(code.expose().to_owned());
    harness.finish().await;
    let text = String::from_utf8(LOGS.lock().unwrap().clone()).unwrap();
    assert!(
        text.contains("signin_session"),
        "the capture saw no statements"
    );
    for secret in &secrets {
        assert!(
            !text.contains(secret.as_str()),
            "a secret leaked into the logs"
        );
    }
}
