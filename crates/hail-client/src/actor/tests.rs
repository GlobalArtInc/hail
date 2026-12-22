use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hail_core::accounts::{ManualAccounts, ManualConfig};
use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, CallbackPages, MemorySecretStore, RedirectMode, SecretStore,
    SystemClock, Transport,
};
use hail_core::avatar::{AvatarLimits, Avatars};
use hail_core::network::{NetworkChanges, NetworkState, NetworkWatch, WatchSettings};
use hail_core::provisioning::{ProvisioningConfig, TokioTimer};
use hail_core::secrets::Backend;
use hail_core::{Core, CoreConfig, CoreEvent};
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};

use super::{Actor, Parts, Subscription};
use crate::client::Health;
use crate::engine::{Lines, NoEngine, NoSignals, SipPort};
use crate::error::ErrorCode;
use crate::request::LifecyclePhase;
use crate::wire::Message;

pub(super) const WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(100);

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct StillNetwork;

impl NetworkWatch for StillNetwork {
    fn current(&self) -> std::io::Result<NetworkState> {
        Ok(NetworkState::default())
    }
}

pub(super) struct Harness {
    pub(super) actor: Actor,
    pub(super) secrets: Arc<MemorySecretStore>,
    core: Arc<Core>,
    dir: PathBuf,
}

fn auth_config() -> AuthConfig {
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

impl Harness {
    pub(super) async fn start() -> Harness {
        let store = Arc::new(MemorySecretStore::new());
        let secrets: Arc<dyn SecretStore> = store.clone();
        Harness::start_with(store, secrets).await
    }

    pub(super) async fn start_with(
        store: Arc<MemorySecretStore>,
        secrets: Arc<dyn SecretStore>,
    ) -> Harness {
        let dir = std::env::temp_dir().join(format!(
            "hail-client-actor-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let config = CoreConfig::new(&dir);
        let core = tokio::task::spawn_blocking(move || Core::start(config))
            .await
            .unwrap()
            .unwrap();
        let core = Arc::new(core);
        let deps = AuthDeps::system(Arc::clone(&secrets));
        let auth = tokio::task::spawn_blocking(move || AuthClient::new(auth_config(), deps))
            .await
            .unwrap()
            .unwrap();
        let port: Arc<dyn SipPort> = Arc::new(NoEngine);
        let lines = Arc::new(Lines::new(port.clone(), core.runtime_handle().clone()));
        let manual = ManualAccounts::start(
            &core,
            lines.clone(),
            Arc::clone(&secrets),
            ManualConfig::default(),
        )
        .await
        .unwrap();
        let actor = Actor::start(Parts {
            core: Arc::clone(&core),
            core_events: core.subscribe().unwrap(),
            engine_events: Box::new(NoSignals),
            port,
            lines,
            manual: Arc::new(manual),
            audio: None,
            auth,
            secrets,
            backend: Backend::Memory,
            provisioning_config: ProvisioningConfig::default(),
            engine_failed: true,
            health: watch::Sender::new(Health::Degraded),
            clock: Arc::new(SystemClock),
            network: NetworkChanges::start(
                Arc::new(StillNetwork),
                Arc::new(TokioTimer),
                WatchSettings::default(),
                core.runtime_handle(),
            )
            .unwrap(),
            initial_phase: LifecyclePhase::Foreground,
            direct_push_issuers: Vec::new(),
            avatars: Avatars::new(
                core.runtime_handle().clone(),
                Arc::new(SystemClock),
                None,
                AvatarLimits::default(),
            ),
        });
        Harness {
            actor,
            secrets: store,
            core,
            dir,
        }
    }

    fn subscribe(&mut self) -> Subscription {
        let (reply, mut answer) = oneshot::channel();
        self.actor.subscribe(reply);
        answer.try_recv().unwrap()
    }

    pub(super) async fn drive(
        &mut self,
        mut answer: oneshot::Receiver<Result<Value, ErrorCode>>,
    ) -> Result<Value, ErrorCode> {
        tokio::time::timeout(WAIT, async {
            loop {
                tokio::select! {
                    outcome = &mut answer => return outcome.unwrap(),
                    Some(joined) = self.actor.work.join_next_with_id() => {
                        self.actor.finished(joined);
                    }
                }
            }
        })
        .await
        .expect("the request was not answered")
    }

    pub(super) async fn stop(self) {
        let (_, inbox) = mpsc::channel(1);
        self.actor.stop(inbox).await;
        if let Ok(core) = Arc::try_unwrap(self.core) {
            core.shutdown().await.unwrap();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn next(subscription: &mut Subscription) -> Option<Message> {
    tokio::time::timeout(QUIET, subscription.recv())
        .await
        .ok()
        .flatten()
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_core_events_resend_the_whole_state() {
    let mut harness = Harness::start().await;
    let mut stream = harness.subscribe();
    assert!(matches!(
        next(&mut stream).await,
        Some(Message::Snapshot { rev: 1, .. })
    ));
    harness.actor.core_event(Some(CoreEvent::AccountsChanged));
    harness
        .actor
        .core_event(Some(CoreEvent::EventsSkipped { count: 3 }));
    assert!(matches!(
        next(&mut stream).await,
        Some(Message::Snapshot { rev: 2, .. })
    ));
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manual_request_waits_for_the_access_binding_in_flight() {
    let mut harness = Harness::start().await;
    let (release, held) = oneshot::channel::<()>();
    harness.actor.bind(async move {
        let _ = held.await;
    });
    let ran = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&ran);
    let (reply, answer) = oneshot::channel();
    harness.actor.spawn_bound(reply, async move {
        seen.store(true, Ordering::SeqCst);
        Ok(Value::Null)
    });
    tokio::time::sleep(QUIET).await;
    assert!(
        !ran.load(Ordering::SeqCst),
        "the request ran before the binding"
    );
    release.send(()).unwrap();
    assert_eq!(harness.drive(answer).await, Ok(Value::Null));
    assert!(ran.load(Ordering::SeqCst));
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_requests_run_in_the_order_they_arrived() {
    let mut harness = Harness::start().await;
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut answers = Vec::new();
    for (index, delay) in [(1, QUIET), (2, Duration::ZERO)] {
        let order = Arc::clone(&order);
        let (reply, answer) = oneshot::channel();
        harness.actor.spawn_bound(reply, async move {
            tokio::time::sleep(delay).await;
            order.lock().unwrap().push(index);
            Ok(Value::Null)
        });
        answers.push(answer);
    }
    for answer in answers {
        assert_eq!(harness.drive(answer).await, Ok(Value::Null));
    }
    assert_eq!(*order.lock().unwrap(), vec![1, 2]);
    harness.stop().await;
}
