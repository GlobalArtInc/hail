use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use hail_client::engine::{CallOp, CallView, EngineAccount, EngineSignal, TransferView, ViewPhase};
use hail_client::wire::{
    AccountStatusWire, Applied, CallPhaseWire, CallWire, Message, Mirror, WireState,
};
use hail_client::{Client, ErrorCode, Request, Subscription};
use hail_core::auth::{Clock, MemorySecretStore};
use hail_core::call_model::{AccountRef, EndReason, EngineCall, EngineCallState, EngineInput};
use hail_core::history::{Entry, HistoryQuery};
use hail_core::secrets::Backend;
use hail_core::{Core, CoreConfig};
use serde_json::{Value, json};

use super::{Rig, TempDir, WAIT, manual_create, request, settled, until};

pub struct StepClock {
    base: SystemTime,
    started: Instant,
    offset: Mutex<Duration>,
}

impl StepClock {
    pub fn advance(&self, by: Duration) {
        *self.offset.lock().unwrap() += by;
    }
}

impl Clock for StepClock {
    fn now(&self) -> Instant {
        self.started + *self.offset.lock().unwrap()
    }

    fn wall(&self) -> SystemTime {
        self.base + *self.offset.lock().unwrap()
    }
}

pub struct Phone {
    pub dir: TempDir,
    pub rig: Rig,
    pub clock: Arc<StepClock>,
    pub client: Client,
    pub stream: Subscription,
    pub mirror: Mirror,
    pub account: String,
    pub line: AccountRef,
}

impl Phone {
    pub async fn start() -> Phone {
        Phone::start_with(manual_create("pass-5150")).await
    }

    pub async fn start_with(create: Request) -> Phone {
        let dir = TempDir::new();
        let mut rig = Rig::new(
            dir.path(),
            Arc::new(MemorySecretStore::new()),
            Backend::Memory,
        );
        let clock = Arc::new(StepClock {
            base: SystemTime::now(),
            started: Instant::now(),
            offset: Mutex::new(Duration::ZERO),
        });
        rig.deps.clock = clock.clone();
        let client = rig.start().await;
        let mut stream = client.subscribe().await.unwrap();
        let mut mirror = Mirror::new();
        settled(&mut stream, &mut mirror).await;
        let created = client.execute(create).await.unwrap();
        let account = created["id"].as_str().unwrap().to_owned();
        until(&mut stream, &mut mirror, |state| {
            state
                .accounts
                .iter()
                .any(|known| known.id == account && known.status == AccountStatusWire::Registered)
        })
        .await;
        let engine = rig.port.registered.lock().unwrap()[0].0;
        Phone {
            dir,
            rig,
            clock,
            client,
            stream,
            mirror,
            account,
            line: AccountRef::new(engine.0),
        }
    }

    pub async fn run(&self, cmd: &str, args: Value) -> Result<Value, ErrorCode> {
        self.client
            .execute(request(json!({ "cmd": cmd, "args": args })))
            .await
    }

    pub async fn on(&self, cmd: &str, call: &str) -> Result<Value, ErrorCode> {
        self.run(cmd, json!({ "callId": call })).await
    }

    pub async fn dial(&mut self, target: &str) -> String {
        let account = self.account.clone();
        let placed = self
            .run(
                "call_dial",
                json!({ "accountId": account, "target": target }),
            )
            .await
            .unwrap();
        let id = placed["callId"].as_str().unwrap().to_owned();
        self.wait(|state| {
            call(state, &id).is_some_and(|call| call.phase == CallPhaseWire::Calling)
        })
        .await;
        id
    }

    pub fn event(&self, input: EngineInput) {
        self.rig.port.signal(EngineSignal::Call(input));
    }

    pub fn state(&self, engine: u64, state: EngineCallState) {
        self.event(EngineInput::CallState {
            call: EngineCall::new(engine),
            state,
        });
    }

    pub fn end(&self, engine: u64, reason: EndReason) {
        self.state(
            engine,
            EngineCallState::Terminated {
                reason,
                sip_status: None,
            },
        );
    }

    pub async fn ring(&mut self, engine: u64, peer: &str) -> String {
        self.event(EngineInput::IncomingCall {
            call: EngineCall::new(engine),
            account: self.line,
            peer: peer.to_owned(),
            display_name: Some("Caller".to_owned()),
        });
        let state = self
            .wait(|state| {
                state
                    .calls
                    .iter()
                    .any(|call| call.peer == peer && call.phase == CallPhaseWire::Incoming)
            })
            .await;
        state
            .calls
            .iter()
            .find(|call| call.peer == peer)
            .unwrap()
            .id
            .clone()
    }

    pub async fn wait(&mut self, done: impl Fn(&WireState) -> bool) -> WireState {
        until(&mut self.stream, &mut self.mirror, done).await
    }

    pub async fn current(&mut self) -> WireState {
        while let Ok(Some(message)) = tokio::time::timeout(Duration::ZERO, self.stream.recv()).await
        {
            assert_eq!(self.mirror.apply(message), Applied::Updated);
        }
        self.mirror.state().unwrap().clone()
    }

    pub fn view(&self, engine: u64, phase: ViewPhase, peer: &str) -> CallView {
        CallView {
            call: EngineCall::new(engine),
            account: EngineAccount(self.line.get()),
            phase,
            peer: peer.to_owned(),
            local_hold: false,
            remote_hold: false,
            muted: false,
        }
    }

    pub async fn skip(&self, calls: Vec<CallView>, transfers: Vec<TransferView>) {
        let port = &self.rig.port;
        *port.calls.lock().unwrap() = calls;
        *port.transfers.lock().unwrap() = transfers;
        port.held_snapshot.send_replace(true);
        let before = port.snapshots.load(Ordering::SeqCst);
        port.signal(EngineSignal::Skipped { count: 1 });
        tokio::time::timeout(WAIT, async {
            while port.snapshots.load(Ordering::SeqCst) == before {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the client did not ask the engine for a snapshot");
    }

    pub async fn settle(&mut self) -> WireState {
        self.rig.port.held_snapshot.send_replace(false);
        tokio::time::timeout(WAIT, async {
            loop {
                let message = self.stream.recv().await.expect("the stream ended");
                let resync = matches!(message, Message::Snapshot { .. });
                assert_eq!(self.mirror.apply(message), Applied::Updated);
                if resync {
                    return self.mirror.state().unwrap().clone();
                }
            }
        })
        .await
        .expect("the client did not resync after the engine snapshot")
    }

    pub fn ops(&self) -> Vec<CallOp> {
        self.rig.port.ops()
    }

    pub async fn flush(&self) {
        self.run("accounts_retry", Value::Null).await.unwrap();
    }

    pub async fn history(self) -> Vec<Entry> {
        self.flush().await;
        let Phone { dir, client, .. } = self;
        tokio::time::timeout(WAIT, client.shutdown())
            .await
            .expect("the client did not stop");
        drop(client);
        let path = dir.path().to_owned();
        let core = tokio::task::spawn_blocking(move || Core::start(CoreConfig::new(path)))
            .await
            .unwrap()
            .unwrap();
        let page = core.history().page(HistoryQuery::first(50)).await.unwrap();
        core.shutdown().await.unwrap();
        drop(dir);
        page.entries
    }
}

pub fn call<'a>(state: &'a WireState, id: &str) -> Option<&'a CallWire> {
    state.calls.iter().find(|call| call.id == id)
}
