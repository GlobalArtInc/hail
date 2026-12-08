mod support;

use std::sync::Arc;

use hail_client::wire::{MethodKind, Mirror, SignInStep, WireState};
use hail_client::{Client, Subscription};
use hail_core::auth::{BrowserOpener, MemorySecretStore};
use hail_core::secrets::Backend;
use serde_json::Value;

use support::signin::{
    FakeBrowser, SigninServer, bare, choose, credentials_step, discover, signed_in,
};
use support::{QUIET, Rig, TempDir, settled, until};

struct Run {
    client: Client,
    stream: Subscription,
    mirror: Mirror,
    _dir: TempDir,
}

async fn run(browser: Option<&Arc<FakeBrowser>>) -> Run {
    let dir = TempDir::new();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    if let Some(browser) = browser {
        rig.deps.browser = Arc::clone(browser) as Arc<dyn BrowserOpener>;
    }
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    Run {
        client,
        stream,
        mirror,
        _dir: dir,
    }
}

async fn step(run: &mut Run, step: SignInStep) -> WireState {
    until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == step
    })
    .await
}

fn kinds(state: &WireState) -> Vec<(&str, MethodKind)> {
    state
        .sign_in
        .methods
        .iter()
        .map(|method| (method.id.as_str(), method.kind))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_password_method_signs_in_through_the_browser_without_a_chooser() {
    let server = SigninServer::start(Vec::new()).await;
    server.advertise_only(&["local"]);
    let browser = FakeBrowser::new(server.issuer(), true);
    let mut run = run(Some(&browser)).await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    let opened = browser.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].path(), "/oauth/authorize");
    assert_eq!(
        server
            .fake
            .exchanged
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_methods_keep_the_chooser_and_a_password_choice_uses_the_browser() {
    let server = SigninServer::start(Vec::new()).await;
    let browser = FakeBrowser::new(server.issuer(), true);
    let mut run = run(Some(&browser)).await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    let found = step(&mut run, SignInStep::Methods).await;
    assert_eq!(
        kinds(&found),
        [
            ("local", MethodKind::Browser),
            ("sso", MethodKind::Browser),
            ("kerberos", MethodKind::Unsupported)
        ]
    );
    assert!(browser.opened.lock().unwrap().is_empty());
    assert_eq!(run.client.execute(choose("local")).await, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    assert_eq!(browser.opened.lock().unwrap().len(), 1);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_password_method_without_a_browser_opens_the_form() {
    let server = SigninServer::start(vec![credentials_step(None)]).await;
    server.advertise_only(&["local"]);
    let mut run = run(None).await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    let form = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Challenge && !state.sign_in.busy
    })
    .await;
    assert_eq!(form.sign_in.challenge.unwrap().step_id, "credentials");
    assert_eq!(
        run.client.execute(bare("signin_back")).await,
        Ok(Value::Null)
    );
    step(&mut run, SignInStep::Address).await;
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_unsupported_method_keeps_the_methods_screen() {
    let server = SigninServer::start(Vec::new()).await;
    server.advertise_only(&["kerberos"]);
    let browser = FakeBrowser::new(server.issuer(), true);
    let mut run = run(Some(&browser)).await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    let found = step(&mut run, SignInStep::Methods).await;
    assert_eq!(kinds(&found), [("kerberos", MethodKind::Unsupported)]);
    tokio::time::sleep(QUIET).await;
    assert!(browser.opened.lock().unwrap().is_empty());
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn back_from_an_auto_started_browser_wait_returns_to_the_address() {
    let server = SigninServer::start(Vec::new()).await;
    server.advertise_only(&["local"]);
    let browser = FakeBrowser::new(server.issuer(), false);
    let mut run = run(Some(&browser)).await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Browser && state.sign_in.busy
    })
    .await;
    assert_eq!(
        run.client.execute(bare("signin_back")).await,
        Ok(Value::Null)
    );
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Address && !state.sign_in.busy
    })
    .await;
    assert!(state.sign_in.methods.is_empty());
    run.client.shutdown().await;
}
