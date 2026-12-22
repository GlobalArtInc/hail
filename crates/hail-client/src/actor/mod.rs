mod audio_session;
mod call_accounts;
mod call_decline;
mod call_engine;
mod call_failure;
mod call_history;
#[cfg(test)]
mod call_history_tests;
mod call_reconcile;
mod call_requests;
mod call_target;
mod calls;
#[cfg(test)]
mod calls_tests;
mod convert;
mod directory;
mod dispatch;
mod export;
#[cfg(test)]
mod export_tests;
mod history;
#[cfg(test)]
mod history_tests;
mod lifecycle;
mod publish;
mod push;
mod restore;
mod session_end;
#[cfg(test)]
mod session_end_tests;
mod signin;
mod signin_outcome;
#[cfg(test)]
mod signin_tests;
mod signin_view;
#[cfg(test)]
mod stop_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hail_core::accounts::ManualAccounts;
use hail_core::audio::AudioDevices;
use hail_core::auth::{AuthClient, Clock, SecretStore};
use hail_core::avatar::Avatars;
use hail_core::call_model::{EngineInput, Input as CallInput};
use hail_core::directory::Directory;
use hail_core::network::NetworkChanges;
use hail_core::provisioning::{DeviceFailure, Provisioning, ProvisioningConfig};
use hail_core::secrets::Backend;
use hail_core::{Core, CoreEvent, EventSubscription};
use hail_proto::discovery::Issuer;
use hail_sip::EngineError;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{Id, JoinError, JoinSet};

pub(crate) use lifecycle::launch_released;
pub use publish::Subscription;

use crate::client::Health;
use crate::engine::{EngineSignal, EngineView, Lines, SipEvents, SipPort};
use crate::error::ErrorCode;
use crate::request::{LifecyclePhase, Request};
use crate::session::{Restored, SIGN_OUT_STOP_WAIT, Stored};
use crate::wire::{AudioWire, CoreStatus, CoreWire, DiagnosticsWire, ServerWire, WireState};
use call_engine::Finished;
use calls::Calls;
pub use history::HISTORY_SEEN_SETTING;
use history::HistoryMarks;
use publish::Publisher;
use signin::{Flow, Outcome};

pub(crate) type Reply = oneshot::Sender<Result<Value, ErrorCode>>;

const NETWORK_ATTEMPTS: u32 = 5;
const NETWORK_RETRY: Duration = Duration::from_secs(1);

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
    Engine(u64, u64, Result<EngineView, EngineError>),
    Calls(Box<Finished>),
    Bound,
    SignIn(Box<Outcome>),
    Unremembered(Issuer),
    Unlocked,
    SignedOut {
        outcome: Result<Value, ErrorCode>,
        standalone: bool,
        kept: bool,
    },
    WakeEnded {
        account: String,
        generation: u64,
    },
    DeviceSent {
        target: Box<push::DeviceTarget>,
        outcome: Result<(), DeviceFailure>,
    },
    DeviceRetry {
        generation: u64,
    },
    Ended,
}

enum SessionState {
    None,
    PersonalOnly,
    Restoring,
    Unrestored,
    SignedIn { server: ServerWire, issuer: Issuer },
    SigningOut(Option<ServerWire>),
    Revoked(ServerWire),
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
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) network: NetworkChanges,
    pub(crate) initial_phase: LifecyclePhase,
    pub(crate) direct_push_issuers: Vec<String>,
    pub(crate) avatars: Avatars,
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
    signin: Flow,
    engine_failed: bool,
    health: watch::Sender<Health>,
    publisher: Publisher,
    work: JoinSet<Work>,
    pending: HashMap<Id, Reply>,
    restore: Option<Id>,
    restore_waiters: Vec<Reply>,
    bindings: watch::Sender<usize>,
    queue_tail: Option<oneshot::Receiver<()>>,
    core_open: bool,
    engine_open: bool,
    stop_wait: Duration,
    history_marks: Arc<HistoryMarks>,
    directory: Option<Directory>,
    calls: Calls,
    clock: Arc<dyn Clock>,
    network: NetworkChanges,
    network_open: bool,
    lifecycle: lifecycle::Lifecycle,
    wakes: push::Wakes,
    session_epoch: u64,
    device: push::DeviceSync,
    direct_push_issuers: Vec<String>,
    avatars: Avatars,
}

impl Actor {
    pub(crate) fn start(parts: Parts) -> Actor {
        let browser = parts.auth.browser_available();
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
            signin: Flow::new(browser),
            engine_failed: parts.engine_failed,
            health: parts.health,
            publisher: Publisher::new(),
            work: JoinSet::new(),
            pending: HashMap::new(),
            restore: None,
            restore_waiters: Vec::new(),
            bindings: watch::Sender::new(0),
            queue_tail: None,
            core_open: true,
            engine_open: !parts.engine_failed,
            stop_wait: SIGN_OUT_STOP_WAIT,
            history_marks: Arc::new(HistoryMarks::default()),
            directory: None,
            calls: Calls::new(),
            clock: parts.clock,
            network: parts.network,
            network_open: true,
            lifecycle: lifecycle::Lifecycle::new(parts.initial_phase),
            wakes: push::Wakes::new(),
            session_epoch: 0,
            device: push::DeviceSync::default(),
            direct_push_issuers: parts.direct_push_issuers,
            avatars: parts.avatars,
        }
    }

    pub(crate) async fn run(mut self, stored: Stored, mut inbox: mpsc::Receiver<Input>) {
        self.history_marks.load(&self.core.settings()).await;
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
                changed = self.network.changed(), if self.network_open => self.network_changed(changed),
                Some(joined) = self.work.join_next_with_id(), if !self.work.is_empty() => {
                    self.finished(joined);
                }
            }
        }
        self.stop(inbox).await;
    }

    fn subscribe(&mut self, reply: oneshot::Sender<Subscription>) {
        let state = self.current();
        let subscription = self.publisher.subscribe(state);
        let _ = reply.send(subscription);
    }

    fn refresh(&mut self) {
        let state = self.current();
        self.publisher.update(state);
    }

    fn resync(&mut self) {
        let state = self.current();
        self.publisher.resync(state);
    }

    fn current(&mut self) -> WireState {
        self.observe();
        self.compute()
    }

    fn core_event(&mut self, event: Option<CoreEvent>) {
        match event {
            Some(CoreEvent::EventsSkipped { .. }) => {
                self.history_marks.changed();
                self.apply_wakes();
                self.sync_device();
                self.resync();
            }
            Some(CoreEvent::HistoryChanged) => {
                self.history_marks.changed();
                self.refresh();
            }
            Some(_) => {
                self.apply_wakes();
                self.sync_device();
                self.refresh();
            }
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
                let mark = self.lines.mark();
                let calls = self.calls.stamp;
                self.work
                    .spawn(async move { Work::Engine(mark, calls, port.snapshot().await) });
            }
            Some(EngineSignal::Call(input)) => self.call_input(CallInput::Engine(input)),
            Some(EngineSignal::Muted { call, muted }) => self.call_muted(call, muted),
            Some(EngineSignal::Stopped { requested }) => {
                self.call_input(CallInput::Engine(EngineInput::EngineStopped));
                if !requested {
                    self.fail("the SIP engine stopped");
                }
            }
            Some(EngineSignal::Other) => {}
            None => {
                self.engine_open = false;
                self.call_input(CallInput::Engine(EngineInput::EngineStopped));
                self.fail("the SIP engine event stream ended");
            }
        }
    }

    fn network_changed(&mut self, changed: bool) {
        if !changed {
            self.network_open = false;
            tracing::warn!("the network watch stopped");
            return;
        }
        if let Err(error) = self.auth.reset_connections() {
            tracing::warn!(%error, "the HTTP connections could not be reset");
        }
        if let Some(provisioning) = &self.provisioning {
            provisioning.network_changed();
        }
        let port = Arc::clone(&self.port);
        self.work.spawn(async move {
            for attempt in 1..=NETWORK_ATTEMPTS {
                match port.network_changed().await {
                    Ok(()) => break,
                    Err(EngineError::Busy) if attempt < NETWORK_ATTEMPTS => {
                        tokio::time::sleep(NETWORK_RETRY).await;
                    }
                    Err(EngineError::Stopped) => {
                        tracing::debug!("no SIP engine runs to take the network change");
                        break;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the SIP engine did not take the network change");
                        break;
                    }
                }
            }
            Work::Ended
        });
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
            Ok((_, Work::Restored(restored))) => self.restore_ended(Some(restored)),
            Ok((_, Work::Engine(mark, calls, view))) => {
                match view {
                    Ok(view) => {
                        self.lines.reconcile(&view, mark);
                        self.reconcile_calls(&view, calls);
                    }
                    Err(error) => tracing::warn!(%error, "the engine snapshot failed"),
                }
                self.resync();
            }
            Ok((id, Work::Calls(finished))) => self.calls_done(id, *finished),
            Ok((_, Work::Bound)) => self.refresh(),
            Ok((id, Work::SignIn(outcome))) => self.signin_done(id, *outcome),
            Ok((id, Work::Unremembered(issuer))) => self.unremembered(id, &issuer),
            Ok((id, Work::Unlocked)) => self.unlocked(id),
            Ok((
                id,
                Work::SignedOut {
                    outcome,
                    standalone,
                    kept,
                },
            )) => self.signed_out(id, outcome, standalone, kept),
            Ok((
                _,
                Work::WakeEnded {
                    account,
                    generation,
                },
            )) => self.wake_ended(account, generation),
            Ok((_, Work::DeviceSent { target, outcome })) => self.device_sent(*target, outcome),
            Ok((_, Work::DeviceRetry { generation })) => self.device_retry(generation),
            Ok((_, Work::Ended)) => {}
            Err(error) => {
                if error.is_cancelled() {
                    tracing::debug!("a cancelled client task ended");
                } else {
                    tracing::error!("a client task stopped before it finished");
                }
                if self.restore == Some(error.id()) {
                    self.restore_ended(None);
                }
                self.signin_lost(error.id());
                self.refresh();
                if let Some(reply) = self.pending.remove(&error.id()) {
                    let _ = reply.send(Err(ErrorCode::Failed));
                }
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
            user: self.user_wire(),
            sign_in: signin_view::view(&self.signin),
            accounts: convert::accounts(&manual, &lines),
            manual_policy: convert::policy(&manual.access),
            calls: self.calls.wire(),
            last_call_failure: self.calls.failure.clone(),
            do_not_disturb: self.calls.model.do_not_disturb(),
            audio: self
                .audio
                .as_ref()
                .map_or_else(AudioWire::unavailable, |devices| {
                    convert::audio(&devices.snapshot())
                }),
            diagnostics: DiagnosticsWire::default(),
            history: self.history_marks.wire(),
        }
    }

    async fn stop(mut self, mut inbox: mpsc::Receiver<Input>) {
        inbox.close();
        while let Some(input) = inbox.recv().await {
            if let Input::Execute { reply, .. } = input {
                let _ = reply.send(Err(ErrorCode::Stopping));
            }
        }
        self.finish_sign_out().await;
        self.work.shutdown().await;
        let signin = self.signin.take_reply();
        for reply in self
            .pending
            .into_values()
            .chain(self.restore_waiters)
            .chain(signin)
        {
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
