#![allow(dead_code)]

pub mod browser;
mod fake;
pub mod tls;

pub use fake::{Fake, FakeServer, Script};

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, BrowserOpenError, BrowserOpener, CallbackPages,
    ChallengeProgress, ManualClock, MemorySecretStore, RedirectMode, SecretStore, Session,
    SrvFuture, SrvLookup, Transport,
};
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::{Url, form_urlencoded};

pub const PASSWORD: &str = "correct horse battery staple";
pub const CODE: &str = "code-7f3a91";
pub const SUCCESS_PAGE: &str = "signed in";
pub const FAILURE_PAGE: &str = "sign-in failed";

pub type Form = BTreeMap<String, String>;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

pub fn method(id: &str, flow: &str) -> Value {
    json!({ "id": id, "type": "password", "label": format!("{id} label"), "flow": flow })
}

pub fn credentials_step() -> Value {
    json!({
        "status": "step",
        "step": "credentials",
        "fields": [
            { "name": "username", "kind": "text", "label": "Email" },
            { "name": "password", "kind": "secret", "label": "Password" }
        ]
    })
}

pub fn code_reply() -> Value {
    json!({ "status": "code", "authorization_code": CODE })
}

pub fn s256(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub fn parse_form(text: &str) -> Form {
    form_urlencoded::parse(text.as_bytes())
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

pub fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, Secret> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Secret::new(*value)))
        .collect()
}

pub struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _url: &Url) -> Result<(), BrowserOpenError> {
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeSrv {
    pub targets: Vec<hail_core::auth::SrvTarget>,
    pub names: Mutex<Vec<String>>,
}

impl SrvLookup for FakeSrv {
    fn lookup<'a>(&'a self, name: &'a str) -> SrvFuture<'a> {
        lock(&self.names).push(name.to_owned());
        let targets = self.targets.clone();
        Box::pin(async move { Ok(targets) })
    }
}

pub fn config(transport: Transport) -> AuthConfig {
    AuthConfig {
        client_id: ClientId::Desktop,
        client_info: ClientInfo {
            app: "hail-desktop".to_owned(),
            version: "1.0.0".to_owned(),
            core: "1.0.0".to_owned(),
            platform: Platform::Macos,
            caps: Vec::new(),
        },
        transport,
        callback_pages: CallbackPages {
            success: SUCCESS_PAGE.to_owned(),
            failure: FAILURE_PAGE.to_owned(),
        },
        browser_timeout: Duration::from_secs(10),
        redirect: RedirectMode::Loopback,
    }
}

pub struct Harness {
    pub server: FakeServer,
    pub store: Arc<MemorySecretStore>,
    pub clock: Arc<ManualClock>,
    pub srv: Arc<FakeSrv>,
    pub client: AuthClient,
}

pub fn deps(
    store: Arc<dyn SecretStore>,
    clock: Arc<ManualClock>,
    browser: Arc<dyn BrowserOpener>,
    srv: Arc<FakeSrv>,
) -> AuthDeps {
    AuthDeps {
        secrets: store,
        clock,
        browser,
        srv,
    }
}

impl Harness {
    pub async fn new(script: Script) -> Harness {
        Harness::with_browser(script, Arc::new(NoBrowser)).await
    }

    pub async fn with_browser(script: Script, browser: Arc<dyn BrowserOpener>) -> Harness {
        Harness::build(
            script,
            browser,
            FakeSrv::default(),
            Transport::TlsOrLoopbackHttp,
        )
        .await
    }

    pub async fn build(
        script: Script,
        browser: Arc<dyn BrowserOpener>,
        srv: FakeSrv,
        transport: Transport,
    ) -> Harness {
        let server = FakeServer::start(script).await;
        let store = Arc::new(MemorySecretStore::new());
        let clock = Arc::new(ManualClock::new());
        let srv = Arc::new(srv);
        let deps = deps(store.clone(), clock.clone(), browser, srv.clone());
        let client = AuthClient::new(config(transport), deps).unwrap();
        Harness {
            server,
            store,
            clock,
            srv,
            client,
        }
    }

    pub fn challenges(&self) -> Vec<Form> {
        lock(&self.server.fake.challenges).clone()
    }

    pub fn tokens(&self) -> Vec<Form> {
        lock(&self.server.fake.tokens).clone()
    }

    pub async fn sign_in(&self) -> Session {
        let server = self.client.discover(&self.server.url()).await.unwrap();
        let mut signin = self.client.challenge(&server, "local").unwrap();
        assert!(matches!(
            signin.begin().await.unwrap(),
            ChallengeProgress::Step(_)
        ));
        let progress = signin
            .answer(inputs(&[
                ("username", "ada@example.com"),
                ("password", PASSWORD),
            ]))
            .await
            .unwrap();
        let ChallengeProgress::SignedIn(session) = progress else {
            panic!("expected a session, got {progress:?}");
        };
        session
    }
}
