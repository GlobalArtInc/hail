mod support;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hail_client::wire::{Mirror, SignInFailure, SignInStep};
use hail_client::{CallbackUrl, Client, ErrorCode, Request, Subscription};
use hail_core::auth::{BrowserOpenError, BrowserOpener, MemorySecretStore, RedirectMode};
use hail_core::secrets::Backend;
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use serde_json::Value;
use url::Url;
use url::form_urlencoded::Serializer;

use support::signin::{CODE, SigninServer, choose, credentials_step, discover, signed_in};
use support::{Rig, TempDir, WAIT, settled, until};

const APP_REDIRECT: &str = "dev.globalart.hail:/oauth/callback";

#[derive(Default)]
struct Sheet {
    refuses: bool,
    opened: Mutex<Vec<Url>>,
    closed: Mutex<Vec<Url>>,
}

impl BrowserOpener for Sheet {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        self.opened.lock().unwrap().push(url.clone());
        if self.refuses {
            return Err(BrowserOpenError("the sheet did not start".to_owned()));
        }
        Ok(())
    }

    fn close(&self, url: &Url) {
        self.closed.lock().unwrap().push(url.clone());
    }
}

struct Run {
    server: SigninServer,
    sheet: Arc<Sheet>,
    client: Arc<Client>,
    stream: Subscription,
    mirror: Mirror,
    _dir: TempDir,
}

impl Run {
    async fn start() -> Run {
        Run::with(Sheet::default()).await
    }

    async fn with(sheet: Sheet) -> Run {
        let server = SigninServer::start(Vec::new()).await;
        let sheet = Arc::new(sheet);
        let dir = TempDir::new();
        let mut rig = Rig::new(
            dir.path(),
            Arc::new(MemorySecretStore::new()),
            Backend::Memory,
        );
        rig.deps.browser = Arc::clone(&sheet) as Arc<dyn BrowserOpener>;
        rig.config.auth.client_id = ClientId::Ios;
        rig.config.auth.redirect = RedirectMode::App {
            uri: APP_REDIRECT.to_owned(),
        };
        let client = Arc::new(rig.start().await);
        let mut stream = client.subscribe().await.unwrap();
        let mut mirror = Mirror::new();
        settled(&mut stream, &mut mirror).await;
        Run {
            server,
            sheet,
            client,
            stream,
            mirror,
            _dir: dir,
        }
    }

    async fn open_sheet(&mut self) -> Url {
        assert_eq!(
            self.client.execute(discover(self.server.issuer())).await,
            Ok(Value::Null)
        );
        tokio::spawn({
            let client = Arc::clone(&self.client);
            async move { client.execute(choose("sso")).await }
        });
        tokio::time::timeout(WAIT, async {
            loop {
                if let Some(url) = self.sheet.opened.lock().unwrap().last() {
                    return url.clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the sheet did not open")
    }

    async fn call_back(&self, query: &[(&str, &str)]) -> Result<Value, ErrorCode> {
        let mut encoded = Serializer::new(String::new());
        for (name, value) in query {
            encoded.append_pair(name, value);
        }
        let url = format!("{APP_REDIRECT}?{}", encoded.finish());
        let request = Request::SigninBrowserCallback(CallbackUrl::new(Secret::new(url)));
        self.client.execute(request).await
    }

    fn issuer(&self) -> String {
        self.server.issuer().to_owned()
    }
}

async fn closed(sheet: &Sheet, url: &Url) {
    tokio::time::timeout(WAIT, async {
        while !sheet.closed.lock().unwrap().contains(url) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the sheet was not closed");
}

fn param(url: &Url, name: &str) -> String {
    url.query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_callback_through_the_app_redirect_signs_in_as_the_ios_client() {
    let mut run = Run::start().await;
    let opened = run.open_sheet().await;
    assert_eq!(param(&opened, "redirect_uri"), APP_REDIRECT);
    assert_eq!(param(&opened, "client_id"), "hail-ios");
    let state = param(&opened, "state");
    let issuer = run.issuer();
    let answer = run
        .call_back(&[("code", CODE), ("state", &state), ("iss", &issuer)])
        .await;
    assert_eq!(answer, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    assert_eq!(run.server.fake.exchanged.load(Ordering::SeqCst), 1);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_denied_callback_ends_the_sign_in_as_rejected() {
    let mut run = Run::start().await;
    let opened = run.open_sheet().await;
    let state = param(&opened, "state");
    let issuer = run.issuer();
    let answer = run
        .call_back(&[
            ("error", "access_denied"),
            ("state", &state),
            ("iss", &issuer),
        ])
        .await;
    assert_eq!(answer, Ok(Value::Null));
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Methods && state.sign_in.failure.is_some()
    })
    .await;
    assert_eq!(state.sign_in.failure, Some(SignInFailure::Rejected));
    assert_eq!(run.server.fake.exchanged.load(Ordering::SeqCst), 0);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_callback_with_another_state_is_refused_before_any_exchange() {
    let mut run = Run::start().await;
    run.open_sheet().await;
    let issuer = run.issuer();
    let answer = run
        .call_back(&[("code", CODE), ("state", "forged-state"), ("iss", &issuer)])
        .await;
    assert_eq!(answer, Ok(Value::Null));
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Methods && state.sign_in.failure.is_some()
    })
    .await;
    assert_eq!(state.sign_in.failure, Some(SignInFailure::Rejected));
    assert_eq!(run.server.fake.exchanged.load(Ordering::SeqCst), 0);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_callback_without_a_browser_step_is_refused() {
    let run = Run::start().await;
    let issuer = run.issuer();
    let answer = run
        .call_back(&[("code", CODE), ("state", "s"), ("iss", &issuer)])
        .await;
    assert_eq!(answer, Err(ErrorCode::Refused));
    assert_eq!(run.server.fake.exchanged.load(Ordering::SeqCst), 0);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_callback_for_the_same_step_is_refused() {
    let mut run = Run::start().await;
    let opened = run.open_sheet().await;
    let state = param(&opened, "state");
    let issuer = run.issuer();
    let callback = [("code", CODE), ("state", state.as_str()), ("iss", &issuer)];
    assert_eq!(run.call_back(&callback).await, Ok(Value::Null));
    assert_eq!(run.call_back(&callback).await, Err(ErrorCode::Refused));
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    assert_eq!(run.server.fake.exchanged.load(Ordering::SeqCst), 1);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_core_closes_the_sheet_when_it_stops_waiting_for_it() {
    let mut run = Run::start().await;
    let opened = run.open_sheet().await;
    assert_eq!(
        run.client.execute(Request::SigninCancel).await,
        Ok(Value::Null)
    );
    closed(&run.sheet, &opened).await;
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sheet_failure_ends_a_browser_method_as_unavailable() {
    let mut run = Run::start().await;
    run.open_sheet().await;
    assert_eq!(
        run.client.execute(Request::SigninBrowserFailed).await,
        Ok(Value::Null)
    );
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Methods && state.sign_in.failure.is_some()
    })
    .await;
    assert_eq!(state.sign_in.failure, Some(SignInFailure::Unavailable));
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_method_whose_sheet_does_not_start_uses_the_form() {
    let mut run = Run::with(Sheet {
        refuses: true,
        ..Sheet::default()
    })
    .await;
    run.server.push(credentials_step(None));
    assert_eq!(
        run.client.execute(discover(run.server.issuer())).await,
        Ok(Value::Null)
    );
    assert_eq!(run.client.execute(choose("local")).await, Ok(Value::Null));
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Challenge && state.sign_in.challenge.is_some()
    })
    .await;
    assert_eq!(state.sign_in.failure, None);
    assert_eq!(run.sheet.opened.lock().unwrap().len(), 1);
    run.client.shutdown().await;
}
