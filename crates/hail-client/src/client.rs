use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hail_core::accounts::ManualAccounts;
use hail_core::audio::AudioDevices;
use hail_core::auth::{AuthClient, AuthDeps};
use hail_core::avatar::{AvatarLimits, Avatars};
use hail_core::diagnostics::Diagnostics;
use hail_core::network::NetworkChanges;
use hail_core::provisioning::TokioTimer;
use hail_core::{Core, CoreConfig};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::actor::{Actor, Input, Parts, Subscription, launch_released};
use crate::config::{ClientConfig, ClientDeps, OpenAudio};
use crate::engine::{EngineAudioSink, Lines, NoEngine, NoSignals, SipEvents, SipPort};
use crate::error::{ErrorCode, StartError};
use crate::request::{LifecyclePhase, Request};
use crate::session;

const INBOX: usize = 64;
const END_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Running,
    Degraded,
    Stopped,
    Crashed,
}

struct Stopper {
    supervisor: JoinHandle<()>,
    port: Arc<dyn SipPort>,
    core: Arc<Core>,
}

pub struct Client {
    inbox: mpsc::Sender<Input>,
    health: watch::Receiver<Health>,
    avatars: Avatars,
    stopper: Mutex<Option<Stopper>>,
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, StartError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| StartError::Task)
}

fn start_audio(core: &Core, open: &OpenAudio, port: &Arc<dyn SipPort>) -> Option<AudioDevices> {
    let backend = match open() {
        Ok(backend) => backend,
        Err(error) => {
            tracing::info!(%error, "audio devices are not available");
            return None;
        }
    };
    let sink = Arc::new(EngineAudioSink::new(Arc::clone(port)));
    match core.start_audio(backend, sink) {
        Ok(devices) => Some(devices),
        Err(error) => {
            tracing::warn!(%error, "audio devices could not be tracked");
            None
        }
    }
}

async fn supervise(actor: JoinHandle<()>, health: watch::Sender<Health>) {
    match actor.await {
        Ok(()) => {
            health.send_replace(Health::Stopped);
        }
        Err(_) => {
            tracing::error!("the client actor failed and the client stopped");
            health.send_replace(Health::Crashed);
        }
    }
}

impl Client {
    pub async fn start(config: ClientConfig, deps: ClientDeps) -> Result<Client, StartError> {
        let ClientConfig {
            data_dir,
            cache_dir,
            secret_store,
            auth,
            engine,
            provisioning,
            manual,
            network,
            initial_phase,
            direct_push_issuers,
        } = config;
        let open = Arc::clone(&deps.secret_store);
        let (secrets, backend) = blocking(move || open(secret_store)).await?;
        let core = blocking(move || Core::start(CoreConfig::new(data_dir)))
            .await?
            .map_err(StartError::Core)?;
        let core = Arc::new(core);
        let network = NetworkChanges::start(
            Arc::clone(&deps.network),
            Arc::new(TokioTimer),
            network,
            core.runtime_handle(),
        )
        .map_err(StartError::Network)?;
        let core_events = core.subscribe().map_err(StartError::Core)?;
        let auth_deps = AuthDeps {
            secrets: Arc::clone(&secrets),
            clock: Arc::clone(&deps.clock),
            browser: Arc::clone(&deps.browser),
            srv: Arc::clone(&deps.srv),
        };
        let auth = blocking(move || AuthClient::new(auth, auth_deps))
            .await?
            .map_err(StartError::Auth)?;
        let stored = session::stored(&core.settings()).await;
        let start_engine = Arc::clone(&deps.engine);
        let (port, engine_events, engine_failed): (Arc<dyn SipPort>, Box<dyn SipEvents>, bool) =
            match blocking(move || start_engine(engine)).await? {
                Ok(started) => (started.port, started.events, false),
                Err(error) => {
                    tracing::error!(%error, "the SIP engine did not start");
                    (Arc::new(NoEngine), Box::new(NoSignals), true)
                }
            };
        if initial_phase == LifecyclePhase::Background {
            launch_released(port.as_ref()).await;
        }
        let lines = Arc::new(Lines::new(Arc::clone(&port), core.runtime_handle().clone()));
        let manual =
            match ManualAccounts::start(&core, lines.clone(), Arc::clone(&secrets), manual).await {
                Ok(manual) => Arc::new(manual),
                Err(error) => {
                    port.shutdown().await;
                    return Err(StartError::Accounts(error));
                }
            };
        let audio = start_audio(&core, &deps.audio, &port);
        let avatars = Avatars::new(
            core.runtime_handle().clone(),
            Arc::clone(&deps.clock),
            cache_dir.as_deref(),
            AvatarLimits::default(),
        );
        let (health_sender, health) = watch::channel(if engine_failed {
            Health::Degraded
        } else {
            Health::Running
        });
        let actor = Actor::start(Parts {
            core: Arc::clone(&core),
            core_events,
            engine_events,
            port: Arc::clone(&port),
            lines,
            manual,
            audio,
            auth,
            secrets,
            backend,
            provisioning_config: provisioning,
            engine_failed,
            health: health_sender.clone(),
            clock: Arc::clone(&deps.clock),
            network,
            initial_phase,
            direct_push_issuers,
            avatars: avatars.clone(),
        });
        let (inbox, receiver) = mpsc::channel(INBOX);
        let runtime = core.runtime_handle().clone();
        let task = runtime.spawn(actor.run(stored, receiver));
        let supervisor = runtime.spawn(supervise(task, health_sender));
        Ok(Client {
            inbox,
            health,
            avatars,
            stopper: Mutex::new(Some(Stopper {
                supervisor,
                port,
                core,
            })),
        })
    }

    pub fn diagnostics(&self) -> Option<Diagnostics> {
        self.stopper
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|stopper| stopper.core.diagnostics())
    }

    pub async fn avatar(&self, user_id: &str, token: &str) -> Option<Vec<u8>> {
        self.avatars
            .get(user_id, token)
            .await
            .map(|bytes| bytes.to_vec())
    }

    pub fn health(&self) -> watch::Receiver<Health> {
        self.health.clone()
    }

    pub async fn execute(&self, request: Request) -> Result<Value, ErrorCode> {
        let (reply, answer) = oneshot::channel();
        if self
            .inbox
            .send(Input::Execute { request, reply })
            .await
            .is_err()
        {
            return Err(self.gone().await);
        }
        match answer.await {
            Ok(outcome) => outcome,
            Err(_) => Err(self.gone().await),
        }
    }

    pub async fn subscribe(&self) -> Result<Subscription, ErrorCode> {
        let (reply, answer) = oneshot::channel();
        if self.inbox.send(Input::Subscribe { reply }).await.is_err() {
            return Err(self.gone().await);
        }
        match answer.await {
            Ok(subscription) => Ok(subscription),
            Err(_) => Err(self.gone().await),
        }
    }

    pub async fn shutdown(&self) {
        let stopper = self
            .stopper
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(Stopper {
            supervisor,
            port,
            core,
        }) = stopper
        else {
            return;
        };
        let _ = self.inbox.send(Input::Stop).await;
        let _ = supervisor.await;
        port.shutdown().await;
        drop(port);
        match Arc::try_unwrap(core) {
            Ok(core) => {
                if let Err(error) = core.shutdown().await {
                    tracing::warn!(%error, "the core did not stop cleanly");
                }
            }
            Err(_) => tracing::warn!("the core is still in use and stops when it is released"),
        }
    }

    async fn gone(&self) -> ErrorCode {
        let mut health = self.health.clone();
        let ended = tokio::time::timeout(
            END_WAIT,
            health.wait_for(|health| matches!(health, Health::Stopped | Health::Crashed)),
        )
        .await;
        match ended {
            Ok(Ok(health)) if *health == Health::Crashed => ErrorCode::Failed,
            _ => ErrorCode::Stopping,
        }
    }
}
