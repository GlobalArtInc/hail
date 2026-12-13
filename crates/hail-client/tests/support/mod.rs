#![allow(dead_code)]

pub mod calls;
pub mod directory;
pub mod engine;
pub mod network;
pub mod sample;
pub mod server;
pub mod signin;
pub mod timer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hail_client::wire::{Applied, ManualPolicyWire, Message, Mirror, WireState};
use hail_client::{Client, ClientConfig, ClientDeps, Request, Subscription};
use hail_core::audio::{
    AudioBackend, AudioDeviceId, AudioError, DeviceInfo, DeviceList, DeviceWatch, HotPlug,
};
use hail_core::auth::{
    AuthConfig, BrowserOpenError, BrowserOpener, CallbackPages, MemorySecretStore, RedirectMode,
    SecretStore, SrvFuture, SrvLookup, SystemClock, Transport,
};
use hail_core::secrets::{Backend, SecretStoreChoice};
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use serde_json::Value;
use url::Url;

pub use engine::{FakePort, fake_engine};
pub use network::FakeNetwork;

pub const WAIT: Duration = Duration::from_secs(10);
pub const QUIET: Duration = Duration::from_millis(300);

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> TempDir {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "hail-client-test-{}-{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _: &Url) -> Result<(), BrowserOpenError> {
        Ok(())
    }

    fn available(&self) -> bool {
        false
    }
}

struct NoSrv;

impl SrvLookup for NoSrv {
    fn lookup<'a>(&'a self, _: &'a str) -> SrvFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub struct FakeAudio;

impl AudioBackend for FakeAudio {
    fn devices(&self) -> Result<DeviceList, AudioError> {
        let device = |id: &str, name: &str, input: bool, output: bool| DeviceInfo {
            id: AudioDeviceId::new(id),
            name: name.to_owned(),
            input,
            output,
        };
        Ok(DeviceList {
            devices: vec![
                device("mic", "Desk Microphone", true, false),
                device("speakers", "Desk Speakers", false, true),
                device("headset", "Headset", true, true),
            ],
            default_input: Some(AudioDeviceId::new("mic")),
            default_output: Some(AudioDeviceId::new("speakers")),
        })
    }

    fn watch(&self, _: HotPlug) -> Result<DeviceWatch, AudioError> {
        Ok(DeviceWatch::new(()))
    }
}

pub fn auth_config() -> AuthConfig {
    AuthConfig {
        client_id: ClientId::Desktop,
        client_info: ClientInfo {
            app: "hail-desktop".to_owned(),
            version: "1.0.0".to_owned(),
            core: "1.0.0".to_owned(),
            platform: Platform::Macos,
            caps: Vec::new(),
        },
        transport: Transport::TlsOrLoopbackHttp,
        callback_pages: CallbackPages {
            success: "signed in".to_owned(),
            failure: "sign-in failed".to_owned(),
        },
        browser_timeout: Duration::from_secs(10),
        redirect: RedirectMode::Loopback,
    }
}

pub struct Rig {
    pub port: Arc<FakePort>,
    pub network: Arc<FakeNetwork>,
    pub store: Arc<MemorySecretStore>,
    pub choices: Arc<Mutex<Vec<SecretStoreChoice>>>,
    pub config: ClientConfig,
    pub deps: ClientDeps,
}

impl Rig {
    pub fn new(dir: &Path, store: Arc<MemorySecretStore>, backend: Backend) -> Rig {
        let (port, engine) = fake_engine();
        let choices = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&choices);
        let opened = Arc::clone(&store);
        let network = Arc::new(FakeNetwork::default());
        let deps = ClientDeps {
            secret_store: Arc::new(move |choice| {
                seen.lock().unwrap().push(choice);
                (Arc::clone(&opened) as Arc<dyn SecretStore>, backend)
            }),
            engine,
            audio: Arc::new(|| Ok(Arc::new(FakeAudio) as Arc<dyn AudioBackend>)),
            clock: Arc::new(SystemClock),
            browser: Arc::new(NoBrowser),
            srv: Arc::new(NoSrv),
            network: network.clone(),
        };
        Rig {
            port,
            network,
            store,
            choices,
            config: ClientConfig::new(dir, auth_config()),
            deps,
        }
    }

    pub async fn start(&self) -> Client {
        Client::start(self.config.clone(), self.deps.clone())
            .await
            .expect("the client did not start")
    }
}

pub async fn next(subscription: &mut Subscription) -> Message {
    tokio::time::timeout(WAIT, subscription.recv())
        .await
        .expect("no stream message arrived")
        .expect("the stream ended")
}

pub async fn quiet(subscription: &mut Subscription) -> Option<Message> {
    tokio::time::timeout(QUIET, subscription.recv())
        .await
        .ok()
        .flatten()
}

pub async fn until(
    subscription: &mut Subscription,
    mirror: &mut Mirror,
    done: impl Fn(&WireState) -> bool,
) -> WireState {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(state) = mirror.state()
                && done(state)
            {
                return state.clone();
            }
            let message = subscription.recv().await.expect("the stream ended");
            assert_eq!(mirror.apply(message), Applied::Updated);
        }
    })
    .await
    .expect("the state did not reach the expected shape")
}

pub async fn settled(subscription: &mut Subscription, mirror: &mut Mirror) -> WireState {
    until(subscription, mirror, |state| {
        state.manual_policy == ManualPolicyWire::Allow
            && state.audio.available
            && state.audio.capture.active.is_some()
            && state.audio.playback.active.is_some()
            && state.audio.ring.active.is_some()
    })
    .await;
    while let Some(message) = quiet(subscription).await {
        assert_eq!(mirror.apply(message), Applied::Updated);
    }
    mirror.state().unwrap().clone()
}

pub fn request(value: Value) -> Request {
    serde_json::from_value(value).expect("the request does not parse")
}

pub fn manual_create(password: &str) -> Request {
    request(serde_json::json!({
        "cmd": "manual_create",
        "args": {
            "label": "Home PBX", "username": "alice", "domain": "pbx.example",
            "transport": "tls", "srtp": "required", "password": password
        }
    }))
}
