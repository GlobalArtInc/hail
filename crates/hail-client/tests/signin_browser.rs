mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use hail_client::wire::{Mirror, SignInFailure, SignInStep};
use hail_client::{Client, ErrorCode};
use hail_core::auth::{BrowserOpenError, BrowserOpener, MemorySecretStore};
use hail_core::secrets::Backend;
use serde_json::Value;
use url::Url;

use support::signin::{FakeBrowser, SigninServer, bare, choose, discover, signed_in};
use support::{QUIET, Rig, TempDir, WAIT, settled, until};

async fn start(
    dir: &TempDir,
    browser: &Arc<FakeBrowser>,
    timeout: Option<Duration>,
) -> (Arc<Client>, hail_client::Subscription, Mirror) {
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.deps.browser = Arc::clone(browser) as Arc<dyn BrowserOpener>;
    if let Some(timeout) = timeout {
        rig.config.auth.browser_timeout = timeout;
    }
    let client = Arc::new(rig.start().await);
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    (client, stream, mirror)
}

fn opened(browser: &FakeBrowser) -> Url {
    browser.opened.lock().unwrap().last().cloned().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_sign_in_opens_the_issuer_and_keeps_the_url_inside_the_client() {
    let server = SigninServer::start(Vec::new()).await;
    let browser = FakeBrowser::new(server.issuer(), true);
    let dir = TempDir::new();
    let (client, mut stream, mut mirror) = start(&dir, &browser, None).await;
    assert_eq!(
        client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    assert_eq!(client.execute(choose("sso")).await, Ok(Value::Null));
    let mut seen = Vec::new();
    let state = tokio::time::timeout(WAIT, async {
        loop {
            if let Some(state) = mirror.state()
                && signed_in(state)
            {
                return state.clone();
            }
            let message = stream.recv().await.unwrap();
            seen.push(serde_json::to_string(&message).unwrap());
            mirror.apply(message);
        }
    })
    .await
    .unwrap();
    assert_eq!(state.session.server.unwrap().domain, "127.0.0.1");
    let url = opened(&browser);
    let issuer = Url::parse(server.issuer()).unwrap();
    assert_eq!(url.origin(), issuer.origin());
    assert_eq!(url.path(), "/oauth/authorize");
    let query: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let state_value = &query.iter().find(|(name, _)| name == "state").unwrap().1;
    let challenge = &query
        .iter()
        .find(|(name, _)| name == "code_challenge")
        .unwrap()
        .1;
    for message in seen {
        assert!(!message.contains("/oauth/authorize"), "{message}");
        assert!(!message.contains(state_value.as_str()), "{message}");
        assert!(!message.contains(challenge.as_str()), "{message}");
    }
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_ends_the_browser_wait_and_a_second_attempt_signs_in() {
    let server = SigninServer::start(Vec::new()).await;
    let browser = FakeBrowser::new(server.issuer(), false);
    let dir = TempDir::new();
    let (client, mut stream, mut mirror) = start(&dir, &browser, None).await;
    assert_eq!(
        client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    let waiting = tokio::spawn({
        let client = Arc::clone(&client);
        async move { client.execute(choose("sso")).await }
    });
    until(&mut stream, &mut mirror, |state| {
        state.sign_in.step == SignInStep::Browser && state.sign_in.busy
    })
    .await;
    assert_eq!(client.execute(choose("sso")).await, Err(ErrorCode::Busy));
    tokio::time::timeout(WAIT, async {
        while browser.opened.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let first = opened(&browser);
    assert_eq!(client.execute(bare("signin_cancel")).await, Ok(Value::Null));
    assert_eq!(waiting.await.unwrap(), Err(ErrorCode::Cancelled));
    let state = until(&mut stream, &mut mirror, |state| {
        state.sign_in.step == SignInStep::Methods && !state.sign_in.busy
    })
    .await;
    assert_eq!(state.sign_in.failure, None);
    let late = Arc::clone(&browser);
    tokio::task::spawn_blocking(move || late.deliver(&first))
        .await
        .unwrap();
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        server.fake.exchanged.load(Ordering::SeqCst),
        0,
        "the cancelled wait still took the browser's answer"
    );

    browser.answering.store(true, Ordering::SeqCst);
    assert_eq!(client.execute(choose("sso")).await, Ok(Value::Null));
    until(&mut stream, &mut mirror, signed_in).await;
    assert_eq!(browser.opened.lock().unwrap().len(), 2);
    assert_eq!(server.fake.exchanged.load(Ordering::SeqCst), 1);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_wait_that_times_out_returns_to_the_methods() {
    let server = SigninServer::start(Vec::new()).await;
    let browser = FakeBrowser::new(server.issuer(), false);
    let dir = TempDir::new();
    let (client, mut stream, mut mirror) =
        start(&dir, &browser, Some(Duration::from_secs(1))).await;
    assert_eq!(
        client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    assert_eq!(client.execute(choose("sso")).await, Ok(Value::Null));
    let state = until(&mut stream, &mut mirror, |state| {
        state.sign_in.failure.is_some()
    })
    .await;
    assert_eq!(state.sign_in.step, SignInStep::Methods);
    assert!(!state.sign_in.busy);
    assert_eq!(state.sign_in.failure, Some(SignInFailure::TimedOut));
    assert_eq!(browser.opened.lock().unwrap().len(), 1);
    client.shutdown().await;
}

struct NoOpener;

impl BrowserOpener for NoOpener {
    fn open(&self, _: &Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError("no browser here".to_owned()))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_that_does_not_open_returns_to_the_methods_as_unavailable() {
    let server = SigninServer::start(Vec::new()).await;
    let dir = TempDir::new();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.deps.browser = Arc::new(NoOpener);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    assert_eq!(
        client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    assert_eq!(client.execute(choose("sso")).await, Ok(Value::Null));
    let state = until(&mut stream, &mut mirror, |state| {
        state.sign_in.failure.is_some()
    })
    .await;
    assert_eq!(state.sign_in.step, SignInStep::Methods);
    assert_eq!(state.sign_in.failure, Some(SignInFailure::Unavailable));
    client.shutdown().await;
}
