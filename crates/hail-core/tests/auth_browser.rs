mod auth_support;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auth_support::browser::{Callback, CallbackBrowser, SlowOpener, send_raw};
use auth_support::{
    CODE, FAILURE_PAGE, FakeSrv, Harness, SUCCESS_PAGE, Script, config, deps, lock, method, s256,
};
use hail_core::auth::{
    AuthClient, AuthError, CallbackError, ManualClock, MemorySecretStore, Transport,
};
use hail_proto::auth::OAuthErrorCode;

async fn browser_harness(callback: Callback) -> (Harness, Arc<CallbackBrowser>) {
    let script = Script {
        methods: vec![method("local", "challenge"), method("sso", "browser")],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let browser = CallbackBrowser::new(&harness.server.fake, callback);
    let client = AuthClient::new(
        config(Transport::TlsOrLoopbackHttp),
        deps(
            harness.store.clone(),
            harness.clock.clone(),
            browser.clone(),
            Arc::new(FakeSrv::default()),
        ),
    )
    .unwrap();
    (Harness { client, ..harness }, browser)
}

async fn run(callback: Callback) -> (Harness, Arc<CallbackBrowser>, Result<(), AuthError>) {
    let (harness, browser) = browser_harness(callback).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let signin = harness.client.browser(&server, "sso").await.unwrap();
    let outcome = signin.complete().await.map(drop);
    (harness, browser, outcome)
}

#[tokio::test]
async fn the_browser_flow_returns_the_code_to_a_one_shot_loopback_listener() {
    let (harness, browser) = browser_harness(Callback::Code).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let signin = harness.client.browser(&server, "sso").await.unwrap();
    let listen = signin.listen_addr();
    assert_eq!(listen.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    let authorize = signin.authorize_url().clone();
    assert_eq!(authorize.origin(), server.issuer().url().origin());
    assert_eq!(authorize.path(), "/oauth/authorize");
    let session = signin.complete().await.unwrap();
    assert_eq!(session.access_token().await.unwrap().expose(), "access-1");

    let opened = lock(&browser.opened).clone().unwrap();
    assert_eq!(opened["response_type"], "code");
    assert_eq!(opened["client_id"], "hail-desktop");
    assert_eq!(opened["method"], "sso");
    assert_eq!(opened["code_challenge_method"], "S256");
    assert_eq!(
        opened["redirect_uri"],
        format!("http://127.0.0.1:{}/cb", listen.port())
    );
    assert!(opened["state"].len() >= 43);
    let tokens = harness.tokens();
    assert_eq!(tokens[0]["code"], CODE);
    assert_eq!(tokens[0]["redirect_uri"], opened["redirect_uri"]);
    assert_eq!(s256(&tokens[0]["code_verifier"]), opened["code_challenge"]);

    let answer = browser.answer();
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.ends_with(SUCCESS_PAGE));
    assert!(answer.contains("cache-control: no-store"));
    assert_eq!(send_raw(listen.port(), "GET /cb HTTP/1.1\r\n\r\n"), "");
}

#[tokio::test]
async fn a_callback_with_a_forged_state_is_refused_before_any_exchange() {
    let (harness, browser, outcome) = run(Callback::WrongState).await;
    assert_eq!(
        outcome,
        Err(AuthError::Callback(CallbackError::StateMismatch))
    );
    assert!(harness.tokens().is_empty());
    let answer = browser.answer();
    assert!(
        answer.starts_with("HTTP/1.1 400 Bad Request\r\n"),
        "{answer}"
    );
    assert!(answer.ends_with(FAILURE_PAGE));
}

#[tokio::test]
async fn a_callback_naming_another_issuer_is_refused() {
    let (harness, _, outcome) = run(Callback::WrongIssuer).await;
    assert_eq!(
        outcome,
        Err(AuthError::Callback(CallbackError::IssuerMismatch))
    );
    assert!(harness.tokens().is_empty());
}

#[tokio::test]
async fn requests_other_than_the_callback_end_the_listener() {
    for callback in [
        Callback::WrongPath,
        Callback::Post,
        Callback::SecondHost,
        Callback::WrongHost,
        Callback::Oversized,
        Callback::DuplicateCode,
        Callback::DuplicateState,
    ] {
        let (harness, _, outcome) = run(callback).await;
        assert_eq!(outcome, Err(AuthError::Callback(CallbackError::Malformed)));
        assert!(harness.tokens().is_empty());
    }
}

#[tokio::test]
async fn a_refusal_from_the_server_is_reported() {
    let (_, browser, outcome) = run(Callback::Refused).await;
    assert!(
        matches!(
            &outcome,
            Err(AuthError::OAuth {
                endpoint: "authorize",
                code: OAuthErrorCode::AccessDenied,
                ..
            })
        ),
        "{outcome:?}"
    );
    assert!(browser.answer().ends_with(FAILURE_PAGE));
}

#[tokio::test]
async fn the_browser_wait_ends_after_the_timeout() {
    let harness = Harness::new(Script {
        methods: vec![method("sso", "browser")],
        ..Script::default()
    })
    .await;
    let browser = CallbackBrowser::new(&harness.server.fake, Callback::Nothing);
    let mut short = config(Transport::TlsOrLoopbackHttp);
    short.browser_timeout = Duration::from_secs(1);
    let client = AuthClient::new(
        short,
        deps(
            Arc::new(MemorySecretStore::new()),
            Arc::new(ManualClock::new()),
            browser,
            Arc::new(FakeSrv::default()),
        ),
    )
    .unwrap();
    let server = client.discover(&harness.server.url()).await.unwrap();
    let signin = client.browser(&server, "sso").await.unwrap();
    let port = signin.listen_addr().port();
    assert_eq!(
        signin.complete().await.err(),
        Some(AuthError::BrowserTimeout)
    );
    assert_eq!(send_raw(port, "GET /cb HTTP/1.1\r\n\r\n"), "");
}

async fn with_slow_opener(callback: Callback) -> Result<(), AuthError> {
    let harness = Harness::new(Script {
        methods: vec![method("sso", "browser")],
        ..Script::default()
    })
    .await;
    let (release, released) = std::sync::mpsc::channel();
    let opener = Arc::new(SlowOpener {
        inner: CallbackBrowser::new(&harness.server.fake, callback),
        release: Mutex::new(released),
    });
    let mut short = config(Transport::TlsOrLoopbackHttp);
    short.browser_timeout = Duration::from_secs(1);
    let client = AuthClient::new(
        short,
        deps(
            Arc::new(MemorySecretStore::new()),
            Arc::new(ManualClock::new()),
            opener,
            Arc::new(FakeSrv::default()),
        ),
    )
    .unwrap();
    let server = client.discover(&harness.server.url()).await.unwrap();
    let signin = client.browser(&server, "sso").await.unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(5), signin.complete())
        .await
        .expect("the sign-in waited for the browser opener");
    drop(release);
    outcome.map(drop)
}

#[tokio::test]
async fn a_callback_is_accepted_while_the_browser_opener_is_still_running() {
    assert_eq!(with_slow_opener(Callback::Code).await, Ok(()));
}

#[tokio::test]
async fn the_browser_timeout_covers_an_opener_that_does_not_return() {
    assert_eq!(
        with_slow_opener(Callback::Nothing).await,
        Err(AuthError::BrowserTimeout)
    );
}
