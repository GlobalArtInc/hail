use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use hail_client::engine::{
    CallFuture, CallOp, EngineAccount, EngineSignal, EngineView, PortFuture, SignalFuture,
    SipEvents, SipPort, StartedEngine, StopFuture,
};
use hail_client::wire::WireState;
use hail_client::{ClientDeps, Request};
use hail_core::audio::{
    AudioBackend, AudioDeviceId, AudioError, DeviceInfo, DeviceList, DeviceWatch, HotPlug,
};
use hail_core::auth::{
    BrowserOpenError, BrowserOpener, MemorySecretStore, SecretStore, SrvFuture, SrvLookup,
    SystemClock,
};
use hail_core::secrets::{Backend, SecretStoreChoice};
use hail_sip::{AccountConfig, AudioDevice, AudioRole, EngineError};
use serde_json::{Value, json};
use tauri::Url;
use tokio::sync::mpsc as async_mpsc;

use crate::bridge::Bridge;
use crate::commands::SharedBridge;
use crate::feed::{Outlet, OutletClosed};
use crate::incoming::{Derive, IncomingCallWire, Panel};
use crate::launch::{Launcher, StoreChoice};
use crate::test_support::ScratchDir;

pub const WAIT: Duration = Duration::from_secs(10);
pub const MANUAL_PASSWORD: &str = "manual-pass-5150";

struct FakePort {
    next: AtomicU64,
}

impl SipPort for FakePort {
    fn register(&self, _: AccountConfig) -> PortFuture<'_, EngineAccount> {
        Box::pin(async move { Ok(EngineAccount(self.next.fetch_add(1, Ordering::SeqCst) + 1)) })
    }

    fn update(&self, _: EngineAccount, _: AccountConfig) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn unregister(&self, _: EngineAccount) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn route_audio(&self, _: AudioRole, _: &AudioDevice) -> Result<(), EngineError> {
        Ok(())
    }

    fn snapshot(&self) -> PortFuture<'_, EngineView> {
        Box::pin(async { Ok(EngineView::default()) })
    }

    fn submit(&self, _: CallOp) -> CallFuture {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn shutdown(&self) -> StopFuture {
        Box::pin(async {})
    }
}

struct QuietEngine;

impl SipEvents for QuietEngine {
    fn recv(&mut self) -> SignalFuture<'_> {
        Box::pin(std::future::pending())
    }
}

struct SignalledEngine(async_mpsc::UnboundedReceiver<EngineSignal>);

impl SipEvents for SignalledEngine {
    fn recv(&mut self) -> SignalFuture<'_> {
        Box::pin(async move {
            match self.0.recv().await {
                Some(signal) => Some(signal),
                None => std::future::pending().await,
            }
        })
    }
}

struct FakeAudio;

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

struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _: &Url) -> Result<(), BrowserOpenError> {
        Ok(())
    }
}

struct NoSrv;

impl SrvLookup for NoSrv {
    fn lookup<'a>(&'a self, _: &'a str) -> SrvFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub fn deps(seen: Arc<Mutex<Vec<SecretStoreChoice>>>) -> ClientDeps {
    ClientDeps {
        secret_store: Arc::new(move |choice| {
            seen.lock().unwrap().push(choice);
            (
                Arc::new(MemorySecretStore::new()) as Arc<dyn SecretStore>,
                Backend::Memory,
            )
        }),
        engine: Arc::new(|_| {
            Ok(StartedEngine {
                port: Arc::new(FakePort {
                    next: AtomicU64::new(0),
                }),
                events: Box::new(QuietEngine),
            })
        }),
        audio: Arc::new(|| Ok(Arc::new(FakeAudio) as Arc<dyn AudioBackend>)),
        clock: Arc::new(SystemClock),
        browser: Arc::new(NoBrowser),
        srv: Arc::new(NoSrv),
    }
}

fn memory() -> Result<SecretStoreChoice, hail_core::secrets::UnknownSecretStore> {
    Ok(SecretStoreChoice::Memory)
}

pub fn launcher_with(choice: StoreChoice, seen: Arc<Mutex<Vec<SecretStoreChoice>>>) -> Launcher {
    Launcher::new(deps(seen), choice)
}

pub fn launcher() -> Launcher {
    launcher_with(memory, Arc::default())
}

#[derive(Default)]
pub struct RecordingPanel {
    pub shown: Mutex<Vec<bool>>,
}

impl Panel for RecordingPanel {
    fn show(&self) {
        self.shown.lock().unwrap().push(true);
    }

    fn hide(&self) {
        self.shown.lock().unwrap().push(false);
    }
}

pub fn bridge_with(dir: &ScratchDir, panel: Arc<dyn Panel>, derive: Derive) -> SharedBridge {
    Arc::new(Bridge::with_derive(
        Some(dir.path().to_path_buf()),
        launcher(),
        panel,
        derive,
    ))
}

pub fn signalled_bridge(
    dir: &ScratchDir,
) -> (SharedBridge, async_mpsc::UnboundedSender<EngineSignal>) {
    let (signals, receiver) = async_mpsc::unbounded_channel();
    let receiver = Mutex::new(Some(receiver));
    let mut deps = deps(Arc::default());
    deps.engine = Arc::new(move |_| {
        let events = receiver
            .lock()
            .unwrap()
            .take()
            .ok_or(EngineError::AlreadyRunning)?;
        Ok(StartedEngine {
            port: Arc::new(FakePort {
                next: AtomicU64::new(0),
            }),
            events: Box::new(SignalledEngine(events)),
        })
    });
    let bridge = Arc::new(Bridge::new(
        Some(dir.path().to_path_buf()),
        Launcher::new(deps, memory),
        Arc::new(RecordingPanel::default()),
    ));
    (bridge, signals)
}

pub fn bridge(dir: &ScratchDir) -> SharedBridge {
    Arc::new(Bridge::new(
        Some(dir.path().to_path_buf()),
        launcher(),
        Arc::new(RecordingPanel::default()),
    ))
}

pub fn ring_accounts(state: &WireState) -> Vec<IncomingCallWire> {
    state
        .accounts
        .iter()
        .enumerate()
        .map(|(index, account)| IncomingCallWire {
            call_id: (index + 1).to_string(),
            name: None,
            number: account.address.clone(),
            account_label: account.label.clone(),
            waiting: index > 0,
        })
        .collect()
}

pub fn request(value: Value) -> Request {
    serde_json::from_value(value).expect("the request does not parse")
}

pub fn select(device: &str) -> Request {
    request(json!({ "cmd": "audio_select", "args": { "role": "capture", "device": device } }))
}

pub fn manual_create() -> Request {
    request(json!({
        "cmd": "manual_create",
        "args": {
            "label": "Home PBX", "username": "alice", "domain": "pbx.example",
            "transport": "tls", "srtp": "required", "password": MANUAL_PASSWORD
        }
    }))
}

pub type Stream = async_mpsc::UnboundedReceiver<Value>;

pub struct Recorder {
    sender: async_mpsc::UnboundedSender<Value>,
    delay: Duration,
}

pub fn recorder() -> (Box<dyn Outlet>, Stream) {
    slow_recorder(Duration::ZERO)
}

pub fn slow_recorder(delay: Duration) -> (Box<dyn Outlet>, Stream) {
    let (sender, receiver) = async_mpsc::unbounded_channel();
    (Box::new(Recorder { sender, delay }), receiver)
}

impl Outlet for Recorder {
    fn send(&self, json: String) -> Result<(), OutletClosed> {
        std::thread::sleep(self.delay);
        let value = serde_json::from_str(&json).expect("a stream message is JSON");
        self.sender.send(value).map_err(|_| OutletClosed)
    }
}

pub struct Valve {
    sender: async_mpsc::UnboundedSender<Value>,
    gate: Mutex<Option<mpsc::Receiver<()>>>,
    sends: AtomicU64,
    delay: Duration,
}

pub fn valve(delay: Duration) -> (Box<dyn Outlet>, Stream, mpsc::Sender<()>) {
    let (sender, receiver) = async_mpsc::unbounded_channel();
    let (open, gate) = mpsc::channel();
    let valve = Valve {
        sender,
        gate: Mutex::new(Some(gate)),
        sends: AtomicU64::new(0),
        delay,
    };
    (Box::new(valve), receiver, open)
}

impl Outlet for Valve {
    fn send(&self, json: String) -> Result<(), OutletClosed> {
        if self.sends.fetch_add(1, Ordering::SeqCst) > 0 {
            let gate = self.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            std::thread::sleep(self.delay);
        }
        let value = serde_json::from_str(&json).expect("a stream message is JSON");
        self.sender.send(value).map_err(|_| OutletClosed)
    }
}

pub struct Flaky {
    accepted: usize,
    sends: Arc<AtomicUsize>,
}

pub fn flaky(accepted: usize) -> (Box<dyn Outlet>, Arc<AtomicUsize>) {
    let sends = Arc::new(AtomicUsize::new(0));
    let outlet = Flaky {
        accepted,
        sends: Arc::clone(&sends),
    };
    (Box::new(outlet), sends)
}

impl Outlet for Flaky {
    fn send(&self, _: String) -> Result<(), OutletClosed> {
        if self.sends.fetch_add(1, Ordering::SeqCst) < self.accepted {
            Ok(())
        } else {
            Err(OutletClosed)
        }
    }
}

pub struct Closed;

impl Outlet for Closed {
    fn send(&self, _: String) -> Result<(), OutletClosed> {
        Err(OutletClosed)
    }
}

#[derive(Debug, Default)]
pub struct Seen {
    pub rev: u64,
    pub state: Value,
}

impl Seen {
    pub fn apply(&mut self, message: &Value) {
        let rev = message["rev"].as_u64().expect("a message has a rev");
        match message["type"].as_str() {
            Some("snapshot") => {
                assert!(rev > self.rev, "{message}");
                self.state = message["state"].clone();
            }
            Some("slice") => {
                assert_eq!(rev, self.rev + 1, "{message}");
                let name = message["slice"].as_str().expect("a slice name");
                self.state[name] = message["value"].clone();
            }
            other => panic!("unexpected message type {other:?}"),
        }
        self.rev = rev;
    }

    fn settled(&self) -> bool {
        self.state["manualPolicy"] == "allow" && !self.state["audio"]["capture"]["active"].is_null()
    }
}

pub async fn settle(stream: &mut Stream, seen: &mut Seen) {
    tokio::time::timeout(WAIT, async {
        while !seen.settled() {
            let message = stream.recv().await.expect("the stream ended");
            seen.apply(&message);
        }
    })
    .await
    .expect("the state did not settle");
    while let Ok(Some(message)) =
        tokio::time::timeout(Duration::from_millis(300), stream.recv()).await
    {
        seen.apply(&message);
    }
}

pub struct Gated {
    gate: Mutex<Option<mpsc::Receiver<()>>>,
}

pub fn gated() -> (Box<dyn Outlet>, mpsc::Sender<()>) {
    let (open, gate) = mpsc::channel();
    (
        Box::new(Gated {
            gate: Mutex::new(Some(gate)),
        }),
        open,
    )
}

impl Outlet for Gated {
    fn send(&self, _: String) -> Result<(), OutletClosed> {
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        Ok(())
    }
}

pub async fn next(stream: &mut async_mpsc::UnboundedReceiver<Value>) -> Value {
    tokio::time::timeout(WAIT, stream.recv())
        .await
        .expect("no stream message arrived")
        .expect("the stream ended")
}
