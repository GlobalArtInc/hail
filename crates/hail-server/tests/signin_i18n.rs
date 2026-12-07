mod authorize_support;
mod common;
mod signin_support;
mod tokens_support;

use authorize_support::*;
use axum::body::Body;
use axum::http::{HeaderValue, Request, header};
use hail_server::http::PeerAddr;
use hail_server::passwords::PasswordPolicy;
use signin_support::{
    CHALLENGE_PATH, PASSWORD, SigninHarness, assert_step, fail, first_form, next_form,
    without_session,
};
use tokens_support::{DESKTOP_CLIENT, Reply, form_request, send, verifier};

const HOME: &str = "198.51.100.7:4000";
const ELSEWHERE: &str = "203.0.113.5:4000";
const RU: &str = "ru-RU,ru;q=0.9,en;q=0.5";
const WRONG_EN: &str = "The email or password is incorrect.";
const WRONG_RU: &str = "Неверный адрес электронной почты или пароль.";

fn with_language(mut request: Request<Body>, peer: &str, language: Option<&str>) -> Request<Body> {
    request
        .extensions_mut()
        .insert(PeerAddr(peer.parse().unwrap()));
    if let Some(language) = language {
        request.headers_mut().insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_str(language).unwrap(),
        );
    }
    request
}

async fn challenge(
    harness: &SigninHarness,
    form: &str,
    peer: &str,
    language: Option<&str>,
) -> Reply {
    let request = form_request(CHALLENGE_PATH, form, Some(DESKTOP_CLIENT));
    send(&harness.router, with_language(request, peer, language)).await
}

async fn begin(harness: &SigninHarness, peer: &str, language: Option<&str>) -> (Reply, String) {
    let form = first_form("hail-desktop", &verifier(), None);
    let reply = challenge(harness, &form, peer, language).await;
    assert_step(&reply, "credentials", None);
    let session = reply.body["auth_session"].as_str().unwrap().to_owned();
    (reply, session)
}

async fn sign_in(
    harness: &SigninHarness,
    username: &str,
    password: &str,
    peer: &str,
    language: Option<&str>,
) -> Reply {
    let (_, session) = begin(harness, peer, language).await;
    let form = next_form(
        "hail-desktop",
        &session,
        &[("username", username), ("password", password)],
    );
    challenge(harness, &form, peer, language).await
}

fn assert_localized(reply: &Reply, language: &str) {
    assert_eq!(reply.headers[header::CONTENT_LANGUAGE], language);
    assert_eq!(reply.headers[header::VARY], "accept-language");
    tokens_support::assert_not_cached(reply);
}

async fn page_get(harness: &SigninHarness, query: &str, language: Option<&str>) -> Reply {
    let request = Request::get(format!("{AUTHORIZE_PATH}?{query}"))
        .body(Body::empty())
        .unwrap();
    send(&harness.router, with_language(request, ELSEWHERE, language)).await
}

async fn page_open(harness: &SigninHarness, language: Option<&str>) -> Page {
    let query = authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier());
    let reply = page_get(harness, &query, language).await;
    assert_page(&reply, 200);
    page_of(&reply)
}

async fn page_submit(
    harness: &SigninHarness,
    page: &Page,
    inputs: &[(&str, &str)],
    peer: &str,
    language: &str,
) -> Reply {
    post(
        harness,
        &form(page, inputs),
        &[("accept-language", language)],
        Some(peer),
    )
    .await
}

fn without_tokens(reply: &Reply) -> String {
    let page = page_of(reply);
    reply
        .raw()
        .replace(&page.session, "")
        .replace(&page.csrf, "")
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_challenge_answers_in_the_locale_the_client_asks_for() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let labels = |reply: &Reply| {
        let fields = &reply.body["fields"];
        (
            fields[0]["label"].as_str().unwrap().to_owned(),
            fields[1]["label"].as_str().unwrap().to_owned(),
        )
    };
    let (russian, _) = begin(&harness, HOME, Some(RU)).await;
    assert_eq!(
        labels(&russian),
        ("Электронная почта".into(), "Пароль".into())
    );
    assert_localized(&russian, "ru");
    let (plain, _) = begin(&harness, HOME, None).await;
    assert_eq!(labels(&plain), ("Email".into(), "Password".into()));
    assert_localized(&plain, "en");
    for (header, expected) in [
        ("nl, ar;q=0.4", "en"),
        ("fr, de;q=0.4", "fr"),
        ("pt-PT;q=0.3, ja;q=0.2", "pt-BR"),
        ("en;q=0.2, ru;q=0.9", "ru"),
        ("ru;q=0.2, en;q=0.9", "en"),
        ("ru;q=0", "en"),
    ] {
        let (reply, _) = begin(&harness, HOME, Some(header)).await;
        assert_localized(&reply, expected);
    }
    let wrong = sign_in(&harness, "ada@example.com", "not it", HOME, Some(RU)).await;
    assert_step(&wrong, "credentials", Some("invalid_credentials"));
    assert_eq!(wrong.body["error"]["message"], WRONG_RU);
    assert_localized(&wrong, "ru");
    let wrong = sign_in(&harness, "ada@example.com", "not it", HOME, None).await;
    assert_eq!(wrong.body["error"]["message"], WRONG_EN);
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn locked_unknown_and_wrong_answers_are_the_same_in_every_locale() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10, HOME).await;
    for language in [None, Some(RU)] {
        let wrong = sign_in(&harness, "ada@example.com", "not it", ELSEWHERE, language).await;
        let unknown = sign_in(
            &harness,
            "nobody@example.com",
            "not it",
            ELSEWHERE,
            language,
        )
        .await;
        let locked = sign_in(&harness, "ada@example.com", PASSWORD, HOME, language).await;
        assert_step(&locked, "credentials", Some("invalid_credentials"));
        for other in [&wrong, &unknown] {
            assert_eq!(locked.status, other.status);
            assert_eq!(locked.headers, other.headers);
            assert_eq!(
                serde_json::to_vec(&without_session(&locked.body)).unwrap(),
                serde_json::to_vec(&without_session(&other.body)).unwrap()
            );
        }
        let expected = if language.is_some() {
            WRONG_RU
        } else {
            WRONG_EN
        };
        assert_eq!(locked.body["error"]["message"], expected);
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_forced_change_step_and_its_policy_errors_are_localised() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), true).await;
    let (_, session) = begin(&harness, HOME, Some(RU)).await;
    let form = next_form(
        "hail-desktop",
        &session,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    );
    let step = challenge(&harness, &form, HOME, Some(RU)).await;
    assert_step(&step, "change_password", None);
    assert_eq!(
        step.body["message"],
        "Выберите новый пароль, чтобы продолжить."
    );
    assert_eq!(step.body["fields"][0]["label"], "Новый пароль");
    assert_eq!(step.body["fields"][1]["label"], "Повторите новый пароль");
    let min = PasswordPolicy::default().min_chars;
    let short = next_form(
        "hail-desktop",
        &session,
        &[("new_password", "short"), ("confirm_password", "short")],
    );
    let ru = challenge(&harness, &short, HOME, Some(RU)).await;
    assert_step(&ru, "change_password", Some("password_policy"));
    assert_eq!(
        ru.body["error"]["message"],
        format!("Пароль слишком короткий. Минимальная длина в символах: {min}.")
    );
    let en = challenge(&harness, &short, HOME, None).await;
    assert_eq!(
        en.body["error"]["message"],
        format!("The password must be at least {min} characters long.")
    );
    let mismatch = next_form(
        "hail-desktop",
        &session,
        &[("new_password", "one"), ("confirm_password", "two")],
    );
    let ru = challenge(&harness, &mismatch, HOME, Some(RU)).await;
    assert_eq!(ru.body["error"]["message"], "Новые пароли не совпадают.");
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_sign_in_page_answers_in_the_locale_the_browser_asks_for() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let russian = page_get(
        &harness,
        &authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier()),
        Some(RU),
    )
    .await;
    assert_page(&russian, 200);
    assert_localized(&russian, "ru");
    for text in [
        "<html lang=\"ru\">",
        "<h1>Вход</h1>",
        "Продолжить: Hail для компьютера",
        "<label for=\"username\">Электронная почта</label>",
        "<label for=\"password\">Пароль</label>",
        "<button type=\"submit\">Войти</button>",
    ] {
        assert!(russian.raw().contains(text), "{text}");
    }
    let english = page_get(
        &harness,
        &authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier()),
        None,
    )
    .await;
    assert_page(&english, 200);
    assert_localized(&english, "en");
    for text in [
        "<html lang=\"en\">",
        "<h1>Sign in</h1>",
        "Continue to Hail for desktop",
        "<label for=\"username\">Email</label>",
        "<button type=\"submit\">Sign in</button>",
    ] {
        assert!(english.raw().contains(text), "{text}");
    }
    let broken = page_get(&harness, "client_id=nope", Some(RU)).await;
    assert_page(&broken, 400);
    assert_localized(&broken, "ru");
    assert!(
        broken
            .raw()
            .contains("Эта ссылка для входа недействительна")
    );
    let page = page_of(&russian);
    let wrong = page_submit(
        &harness,
        &page,
        &[("username", "ada@example.com"), ("password", "not it")],
        ELSEWHERE,
        RU,
    )
    .await;
    assert_page(&wrong, 200);
    assert_localized(&wrong, "ru");
    assert!(wrong.raw().contains(WRONG_RU));
    assert!(!wrong.raw().contains(WRONG_EN));
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_locked_name_gets_the_same_page_as_a_wrong_password_in_every_locale() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    fail(&harness, "ada@example.com", 10, HOME).await;
    for language in [RU, "en"] {
        let wrong_page = page_open(&harness, Some(language)).await;
        let wrong = page_submit(
            &harness,
            &wrong_page,
            &[("username", "ada@example.com"), ("password", "not it")],
            ELSEWHERE,
            language,
        )
        .await;
        let locked_page = page_open(&harness, Some(language)).await;
        let locked = page_submit(
            &harness,
            &locked_page,
            &[("username", "ada@example.com"), ("password", PASSWORD)],
            HOME,
            language,
        )
        .await;
        assert_page(&wrong, 200);
        assert_page(&locked, 200);
        assert_eq!(locked.headers, wrong.headers);
        assert_eq!(without_tokens(&locked), without_tokens(&wrong));
        let expected = if language == RU { WRONG_RU } else { WRONG_EN };
        assert!(locked.raw().contains(expected));
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_sign_in_page_answers_in_every_language_the_browser_can_ask_for() {
    let harness = SigninHarness::new().await;
    let query = authorize_query("hail-desktop", DESKTOP_REDIRECT, &verifier());
    for (header, tag) in [
        ("de-AT,de;q=0.9", "de"),
        ("es-MX", "es"),
        ("fr-CA", "fr"),
        ("it", "it"),
        ("pl-PL", "pl"),
        ("ja-JP", "ja"),
        ("tr", "tr"),
        ("sr-Cyrl-RS", "sr-Latn"),
        ("pt-PT", "pt-BR"),
        ("zh-SG", "zh-CN"),
        ("zh-TW,en;q=0.5", "en"),
        ("ru;q=0, nl", "en"),
    ] {
        let reply = page_get(&harness, &query, Some(header)).await;
        assert_page(&reply, 200);
        assert_localized(&reply, tag);
        assert!(
            reply.raw().contains(&format!("<html lang=\"{tag}\">")),
            "{header}"
        );
    }
    harness.finish().await;
}
