mod convert;
mod dispatch;
mod publish;

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use hail_core::accounts::ManualAccounts;
use hail_core::audio::AudioDevices;
use hail_core::auth::{AuthClient, SecretStore};
use hail_core::provisioning::{
    AccountEngine, Provisioning, ProvisioningConfig, ProvisioningStatus,
};
use hail_core::secrets::Backend;
use hail_core::{Core, CoreEvent, EventSubscription};
use hail_sip::EngineError;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{Id, JoinError, JoinSet};

pub use publish::Subscription;

use crate::client::Health;
use crate::engine::{EngineSignal, EngineView, Lines, SipEvents, SipPort};
use crate::error::ErrorCode;
use crate::request::Request;
use crate::session::{self, Restored, Stored};
use crate::wire::{
    AudioWire, CoreStatus, CoreWire, DiagnosticsWire, HistoryWire, ServerWire, SessionKind,
    SessionWire, SignInWire, WireState,
};
use publish::Publisher;

pub(crate) type Reply = oneshot::Sender<Result<Value, ErrorCode>>;

struct Binding(watch::Sender<usize>);

impl Drop for Binding {
    fn drop(&mut self) {
        self.0.send_modify(|running| *running -= 1);
    }
}

pub(crate) enum Input {
    Execute {
        request: Request,
        reply: Reply,
    },
    Subscribe {
        reply: oneshot::Sender<Subscription>,
    },
    Stop,
}

enum Work {
    Answer(Result<Value, ErrorCode>),
    Restored(Restored),
    Engine(Result<EngineView, EngineError>),
    Bound,
}

enum SessionState {
    None,
    Restoring,
    Unrestored,
    Restored(ServerWire),
}

pub(crate) struct Parts {
    pub(crate) core: Arc<Core>,
    pub(crate) core_events: EventSubscription,
    pub(crate) engine_events: Box<dyn SipEvents>,
    pub(crate) port: Arc<dyn SipPort>,
    pub(crate) lines: Arc<Lines>,
    pub(crate) manual: Arc<ManualAccounts>,
    pub(crate) audio: Option<AudioDevices>,
    pub(crate) auth: AuthClient,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) backend: Backend,
    pub(crate) provisioning_config: ProvisioningConfig,
    pub(crate) engine_failed: bool,
    pub(crate) health: watch::Sender<Health>,
}

pub(crate) struct Actor {
    core: Arc<Core>,
    core_events: EventSubscription,
    engine_events: Box<dyn SipEvents>,
    port: Arc<dyn SipPort>,
    lines: Arc<Lines>,
    manual: Arc<ManualAccounts>,
    audio: Option<AudioDevices>,
    auth: AuthClient,
    secrets: Arc<dyn SecretStore>,
    backend: Backend,
    provisioning_config: ProvisioningConfig,
    provisioning: Option<Arc<Provisioning>>,
    session: SessionState,
    engine_failed: bool,
    health: watch::Sender<Health>,
    publisher: Publisher,
    work: JoinSet<Work>,
    pending: HashMap<Id, Reply>,
    restore: Option<Id>,
    bindings: watch::Sender<usize>,
    core_open: bool,
    engine_open: bool,
}

impl Actor {
    pub(crate) fn start(parts: Parts) -> Actor {
        Actor {
            core: parts.core,
            core_events: parts.core_events,
            engine_events: parts.engine_events,
            port: parts.port,
            lines: parts.lines,
            manual: parts.manual,
            audio: parts.audio,
            auth: parts.auth,
            secrets: parts.secrets,
            backend: parts.backend,
            provisioning_config: parts.provisioning_config,
            provisioning: None,
            session: SessionState::None,
            engine_failed: parts.engine_failed,
            health: parts.health,
            publisher: Publisher::new(),
            work: JoinSet::new(),
            pending: HashMap::new(),
            restore: None,
            bindings: watch::Sender::new(0),
            core_open: true,
            engine_open: !parts.engine_failed,
        }
    }

    pub(crate) async fn run(mut self, stored: Stored, mut inbox: mpsc::Receiver<Input>) {
        self.begin(stored);
        loop {
            tokio::select! {
                input = inbox.recv() => match input {
                    Some(Input::Execute { request, reply }) => self.execute(request, reply),
                    Some(Input::Subscribe { reply }) => self.subscribe(reply),
                    Some(Input::Stop) | None => break,
                },
                event = self.core_events.recv(), if self.core_open => self.core_event(event),
                signal = self.engine_events.recv(), if self.engine_open => self.engine_signal(signal),
                Some(joined) = self.work.join_next_with_id(), if !self.work.is_empty() => {
                    self.finished(joined);
                }
            }
        }
        self.stop(inbox).await;
    }

    fn begin(&mut self, stored: Stored) {
        match stored {
            Stored::None => self.standalone(),
            Stored::Unreadable => self.session = SessionState::Unrestored,
            Stored::Issuer(issuer) => {
                self.session = SessionState::Restoring;
                let secrets = Arc::clone(&self.secrets);
                let auth = self.auth.clone();
                let handle = self.work.spawn(async move {
                    Work::Restored(session::restore(issuer, secrets, auth).await)
                });
                self.restore = Some(handle.id());
            }
        }
    }

    fn standalone(&mut self) {
        self.session = SessionState::None;
        let manual = Arc::clone(&self.manual);
        self.bind(async move {
            if let Err(error) = manual.standalone().await {
                tracing::warn!(%error, "manual accounts could not be enabled without a session");
            }
        });
    }

    fn bind(&mut self, binding: impl Future<Output = ()> + Send + 'static) {
        self.bindings.send_modify(|running| *running += 1);
        let done = Binding(self.bindings.clone());
        self.work.spawn(async move {
            binding.await;
            drop(done);
            Work::Bound
        });
    }

    fn subscribe(&mut self, reply: oneshot::Sender<Subscription>) {
        let state = self.compute();
        let subscription = self.publisher.subscribe(state);
        let _ = reply.send(subscription);
    }

    fn refresh(&mut self) {
        let state = self.compute();
        self.publisher.update(state);
    }

    fn resync(&mut self) {
        let state = self.compute();
        self.publisher.resync(state);
    }

    fn core_event(&mut self, event: Option<CoreEvent>) {
        match event {
            Some(CoreEvent::EventsSkipped { .. }) => self.resync(),
            Some(_) => self.refresh(),
            None => {
                self.core_open = false;
                self.fail("the core event bus closed");
            }
        }
    }

    fn engine_signal(&mut self, signal: Option<EngineSignal>) {
        match signal {
            Some(EngineSignal::Registration { account, state }) => {
                self.lines.note(account, state);
                self.refresh();
            }
            Some(EngineSignal::Skipped { .. }) => {
                let port = Arc::clone(&self.port);
                self.work
                    .spawn(async move { Work::Engine(port.snapshot().await) });
            }
            Some(EngineSignal::Stopped { requested: false }) => {
                self.fail("the SIP engine stopped");
            }
            Some(EngineSignal::Stopped { requested: true } | EngineSignal::Other) => {}
            None => {
                self.engine_open = false;
                self.fail("the SIP engine event stream ended");
            }
        }
    }

    fn fail(&mut self, reason: &'static str) {
        if !self.engine_failed {
            tracing::error!(reason, "the client lost a runtime part");
        }
        self.engine_failed = true;
        self.health.send_replace(Health::Degraded);
        self.refresh();
    }

    fn finished(&mut self, joined: Result<(Id, Work), JoinError>) {
        match joined {
            Ok((id, Work::Answer(outcome))) => {
                self.refresh();
                if let Some(reply) = self.pending.remove(&id) {
                    let _ = reply.send(outcome);
                }
            }
            Ok((_, Work::Restored(restored))) => {
                self.restore = None;
                self.restored(restored);
            }
            Ok((_, Work::Engine(view))) => {
                match view {
                    Ok(view) => self.lines.reconcile(&view),
                    Err(error) => tracing::warn!(%error, "the engine snapshot failed"),
                }
                self.resync();
            }
            Ok((_, Work::Bound)) => self.refresh(),
            Err(error) => {
                tracing::error!("a client task stopped before it finished");
                if self.restore == Some(error.id()) {
                    self.restore = None;
                    self.session = SessionState::Unrestored;
                }
                self.refresh();
                if let Some(reply) = self.pending.remove(&error.id()) {
                    let _ = reply.send(Err(ErrorCode::Failed));
                }
            }
        }
    }

    fn restored(&mut self, restored: Restored) {
        match restored {
            Restored::NoSession => self.standalone(),
            Restored::Unreachable => self.session = SessionState::Unrestored,
            Restored::Session { session, server } => {
                let wire = ServerWire {
                    domain: server.domain().to_owned(),
                    name: server.name().to_owned(),
                    dev_mode: server.dev_mode(),
                };
                let engine: Arc<dyn AccountEngine> = self.lines.clone();
                match Provisioning::start(
                    &self.core,
                    session,
                    engine,
                    self.provisioning_config.clone(),
                ) {
                    Ok(provisioning) => {
                        let provisioning = Arc::new(provisioning);
                        let manual = Arc::clone(&self.manual);
                        let followed = Arc::clone(&provisioning);
                        self.bind(async move {
                            if let Err(error) = manual.follow(&followed).await {
                                tracing::warn!(%error, "manual accounts could not follow the session");
                            }
                        });
                        self.provisioning = Some(provisioning);
                        self.session = SessionState::Restored(wire);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "provisioning did not start for the stored session");
                        self.session = SessionState::Unrestored;
                    }
                }
            }
        }
        self.refresh();
    }

    fn session_wire(&self) -> SessionWire {
        match &self.session {
            SessionState::None => SessionWire::none(),
            SessionState::Restoring => signed_in(None, true, false),
            SessionState::Unrestored => signed_in(None, false, false),
            SessionState::Restored(server) => {
                let status = self
                    .provisioning
                    .as_ref()
                    .map(|provisioning| provisioning.snapshot().status);
                let reachable = !matches!(
                    status,
                    Some(ProvisioningStatus::Offline | ProvisioningStatus::GraceExpired)
                );
                let revoked = matches!(status, Some(ProvisioningStatus::Revoked { .. }));
                signed_in(Some(server.clone()), reachable, revoked)
            }
        }
    }

    fn compute(&self) -> WireState {
        let manual = self.manual.snapshot();
        let lines = self.lines.view();
        WireState {
            core: CoreWire {
                status: if self.engine_failed {
                    CoreStatus::Failed
                } else {
                    CoreStatus::Running
                },
                data_dir_ready: true,
            },
            secret_store: convert::secret_store(self.backend),
            session: self.session_wire(),
            sign_in: SignInWire::default(),
            accounts: convert::accounts(&manual, &lines),
            manual_policy: convert::policy(&manual.access),
            calls: Vec::new(),
            do_not_disturb: false,
            audio: self
                .audio
                .as_ref()
                .map_or_else(AudioWire::unavailable, |devices| {
                    convert::audio(&devices.snapshot())
                }),
            diagnostics: DiagnosticsWire::default(),
            history: HistoryWire {
                rev: 0,
                seen_until_ms: 0,
            },
        }
    }

    async fn stop(mut self, mut inbox: mpsc::Receiver<Input>) {
        inbox.close();
        while let Some(input) = inbox.recv().await {
            if let Input::Execute { reply, .. } = input {
                let _ = reply.send(Err(ErrorCode::Stopping));
            }
        }
        self.work.shutdown().await;
        for (_, reply) in self.pending.drain() {
            let _ = reply.send(Err(ErrorCode::Stopping));
        }
        self.publisher.close();
        if let Some(provisioning) = self.provisioning.take()
            && let Ok(provisioning) = Arc::try_unwrap(provisioning)
        {
            provisioning.shutdown().await;
        }
        if let Ok(manual) = Arc::try_unwrap(self.manual) {
            manual.shutdown().await;
        }
    }
}

fn signed_in(server: Option<ServerWire>, reachable: bool, revoked: bool) -> SessionWire {
    SessionWire {
        kind: SessionKind::SignedIn,
        revoked,
        server,
        reachable,
    }
}
