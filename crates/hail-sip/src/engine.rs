use std::ffi::CString;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hail_sip_sys::ffi;
use tokio::sync::{broadcast, oneshot, watch};

use crate::audio::{AudioDevice, AudioRole, PreparedAudio};
use crate::config::{
    AccountConfig, AccountPolicy, DtmfMode, EngineConfig, PreparedAccount, check_policy,
    prepare_account, prepare_digits, prepare_engine, prepare_target, reject_status,
};
use crate::error::{EngineError, Stage};
use crate::event::{EventStream, Snapshot};
use crate::runtime;

const START_TIMEOUT: Duration = Duration::from_secs(15);
const DROP_WAIT: Duration = Duration::from_millis(2_500);
#[cfg(test)]
const THREAD_EXIT_WAIT: Duration = Duration::from_secs(5);
pub(crate) const WAKE_ID: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccountId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CallId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransferId(pub(crate) u64);

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "account-{}", self.0)
    }
}

impl fmt::Display for CallId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "call-{}", self.0)
    }
}

impl fmt::Display for TransferId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "transfer-{}", self.0)
    }
}

pub(crate) type Responder<T> = oneshot::Sender<Result<T, EngineError>>;

pub(crate) enum Command {
    RegisterAccount {
        account: Box<PreparedAccount>,
        reply: Responder<AccountId>,
    },
    UnregisterAccount {
        account: AccountId,
        reply: Responder<()>,
    },
    UpdateAccount {
        account: AccountId,
        config: Box<PreparedAccount>,
        reply: Responder<()>,
    },
    Call {
        account: AccountId,
        target: CString,
        reply: Responder<CallId>,
    },
    Answer {
        call: CallId,
        reply: Responder<()>,
    },
    Reject {
        call: CallId,
        status: u16,
        reply: Responder<()>,
    },
    Hangup {
        call: CallId,
        reply: Responder<()>,
    },
    Hold {
        call: CallId,
        hold: bool,
        reply: Responder<()>,
    },
    SendDtmf {
        call: CallId,
        digits: Vec<u8>,
        mode: Option<DtmfMode>,
        reply: Responder<()>,
    },
    TransferBlind {
        call: CallId,
        target: CString,
        reply: Responder<()>,
    },
    TransferAttended {
        call: CallId,
        other: CallId,
        reply: Responder<()>,
    },
    AcceptTransfer {
        id: TransferId,
        reply: Responder<CallId>,
    },
    RejectTransfer {
        id: TransferId,
        status: u16,
        reply: Responder<()>,
    },
    Snapshot {
        reply: Responder<Snapshot>,
    },
    SetAudioDevice {
        role: AudioRole,
        device: CString,
        reply: Responder<()>,
    },
    SetMute {
        call: CallId,
        muted: bool,
        reply: Responder<()>,
    },
    NetworkChanged {
        reply: Responder<()>,
    },
    AudioSession {
        active: bool,
        reply: Responder<()>,
    },
    PauseRegistrations {
        paused: bool,
        reply: Responder<()>,
    },
    SetRegistration {
        account: AccountId,
        on: bool,
        reply: Responder<()>,
    },
    #[cfg(test)]
    Test(Box<dyn FnOnce() + Send>),
}

impl Command {
    pub(crate) fn refuse(self, error: EngineError) {
        match self {
            Command::RegisterAccount { reply, .. } => {
                answer(reply, Err(error));
            }
            Command::Call { reply, .. } | Command::AcceptTransfer { reply, .. } => {
                answer(reply, Err(error));
            }
            Command::Snapshot { reply } => {
                answer(reply, Err(error));
            }
            Command::UnregisterAccount { reply, .. }
            | Command::UpdateAccount { reply, .. }
            | Command::Answer { reply, .. }
            | Command::Reject { reply, .. }
            | Command::Hangup { reply, .. }
            | Command::Hold { reply, .. }
            | Command::SendDtmf { reply, .. }
            | Command::TransferBlind { reply, .. }
            | Command::TransferAttended { reply, .. }
            | Command::RejectTransfer { reply, .. }
            | Command::SetAudioDevice { reply, .. }
            | Command::SetMute { reply, .. }
            | Command::AudioSession { reply, .. }
            | Command::NetworkChanged { reply }
            | Command::PauseRegistrations { reply, .. }
            | Command::SetRegistration { reply, .. } => {
                answer(reply, Err(error));
            }
            #[cfg(test)]
            Command::Test(_) => {}
        }
    }
}

pub(crate) fn answer<T>(reply: Responder<T>, result: Result<T, EngineError>) -> bool {
    reply.send(result).is_ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum StopKind {
    None = 0,
    Requested = 1,
    Dropped = 2,
}

impl StopKind {
    fn from_u8(value: u8) -> StopKind {
        match value {
            1 => StopKind::Requested,
            2 => StopKind::Dropped,
            _ => StopKind::None,
        }
    }

    pub(crate) fn grace(self) -> Duration {
        match self {
            StopKind::Dropped => Duration::from_millis(1_000),
            StopKind::None | StopKind::Requested => Duration::from_millis(3_000),
        }
    }
}

pub(crate) struct Waker(NonNull<ffi::Mqueue>);

unsafe impl Send for Waker {}

impl Waker {
    pub(crate) fn new(queue: NonNull<ffi::Mqueue>) -> Waker {
        Waker(queue)
    }

    pub(crate) fn into_raw(self) -> *mut ffi::Mqueue {
        self.0.as_ptr()
    }
}

pub(crate) struct Shared {
    waker: Mutex<Option<Waker>>,
    wake_pending: AtomicBool,
    accepting: AtomicBool,
    stop: AtomicU8,
    missed_wakeups: AtomicU64,
    done: Mutex<bool>,
    done_signal: Condvar,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            waker: Mutex::new(None),
            wake_pending: AtomicBool::new(false),
            accepting: AtomicBool::new(false),
            stop: AtomicU8::new(StopKind::None as u8),
            missed_wakeups: AtomicU64::new(0),
            done: Mutex::new(false),
            done_signal: Condvar::new(),
        }
    }

    pub(crate) fn install_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    pub(crate) fn take_waker(&self) -> Option<Waker> {
        self.waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub(crate) fn set_accepting(&self, accepting: bool) {
        self.accepting.store(accepting, Ordering::SeqCst);
    }

    pub(crate) fn clear_wake(&self) {
        self.wake_pending.store(false, Ordering::SeqCst);
    }

    pub(crate) fn stop_request(&self) -> StopKind {
        StopKind::from_u8(self.stop.load(Ordering::SeqCst))
    }

    pub(crate) fn request_stop(&self, kind: StopKind) {
        self.stop.fetch_max(kind as u8, Ordering::SeqCst);
        self.wake();
    }

    pub(crate) fn wake(&self) {
        if self.wake_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        if lost_wake::take() {
            return;
        }
        let guard = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
        let pushed = match guard.as_ref() {
            Some(waker) => {
                let code = unsafe { ffi::mqueue_push(waker.0.as_ptr(), WAKE_ID, ptr::null_mut()) };
                code == 0
            }
            None => false,
        };
        if !pushed {
            self.wake_pending.store(false, Ordering::SeqCst);
            self.missed_wakeups.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn mark_done(&self) {
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        *done = true;
        self.done_signal.notify_all();
    }

    fn is_done(&self) -> bool {
        *self.done.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_done(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        while !*done {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            done = self
                .done_signal
                .wait_timeout(done, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

#[must_use = "a reply does nothing unless awaited; dropping it cancels a command that has not run yet"]
pub struct Reply<T> {
    receiver: oneshot::Receiver<Result<T, EngineError>>,
}

impl<T> fmt::Debug for Reply<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reply")
    }
}

impl<T> Future for Reply<T> {
    type Output = Result<T, EngineError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.receiver)
            .poll(cx)
            .map(|outcome| outcome.unwrap_or(Err(EngineError::Stopped)))
    }
}

pub struct SipEngine {
    commands: SyncSender<Command>,
    shared: Arc<Shared>,
    policy: AccountPolicy,
    audio: PreparedAudio,
    stopped: watch::Receiver<bool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for SipEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SipEngine")
            .field("stopped", &self.is_stopped())
            .finish_non_exhaustive()
    }
}

impl SipEngine {
    pub fn start(config: EngineConfig) -> Result<(SipEngine, EventStream), EngineError> {
        let prepared = prepare_engine(&config)?;
        let policy = prepared.policy;
        let audio = prepared.audio.clone();
        let (command_tx, command_rx) = mpsc::sync_channel(prepared.command_queue);
        let (event_tx, event_rx) = broadcast::channel(prepared.event_buffer);
        let (stopped_tx, stopped_rx) = watch::channel(false);
        let (ready_tx, ready_rx) = mpsc::channel();
        let shared = Arc::new(Shared::new());
        let setup = runtime::Setup {
            prepared,
            commands: command_rx,
            events: event_tx,
            shared: Arc::clone(&shared),
            ready: ready_tx,
            stopped: stopped_tx,
        };
        let thread = thread::Builder::new()
            .name("hail-sip-engine".to_owned())
            .spawn(move || runtime::run(setup))
            .map_err(|error| EngineError::Start {
                stage: Stage::Thread,
                code: error.raw_os_error().unwrap_or(-1),
            })?;
        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok((
                SipEngine {
                    commands: command_tx,
                    shared,
                    policy,
                    audio,
                    stopped: stopped_rx,
                    thread: Mutex::new(Some(thread)),
                },
                EventStream::new(event_rx),
            )),
            Ok(Err(error)) => {
                join_engine_thread(thread);
                Err(error)
            }
            Err(RecvTimeoutError::Timeout) => {
                shared.request_stop(StopKind::Dropped);
                Err(EngineError::StartTimeout)
            }
            Err(RecvTimeoutError::Disconnected) => {
                join_engine_thread(thread);
                Err(EngineError::Internal)
            }
        }
    }

    pub fn register_account(&self, config: AccountConfig) -> Result<Reply<AccountId>, EngineError> {
        let account = Box::new(prepare_account(&config)?);
        check_policy(&account, self.policy)?;
        self.submit(|reply| Command::RegisterAccount { account, reply })
    }

    pub fn unregister_account(&self, account: AccountId) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::UnregisterAccount { account, reply })
    }

    pub fn update_account(
        &self,
        account: AccountId,
        config: AccountConfig,
    ) -> Result<Reply<()>, EngineError> {
        let config = Box::new(prepare_account(&config)?);
        check_policy(&config, self.policy)?;
        self.submit(|reply| Command::UpdateAccount {
            account,
            config,
            reply,
        })
    }

    pub fn call(&self, account: AccountId, target_uri: &str) -> Result<Reply<CallId>, EngineError> {
        let target = prepare_target(target_uri)?;
        self.submit(|reply| Command::Call {
            account,
            target,
            reply,
        })
    }

    pub fn answer(&self, call: CallId) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::Answer { call, reply })
    }

    pub fn reject(&self, call: CallId, status: u16) -> Result<Reply<()>, EngineError> {
        reject_status(status)?;
        self.submit(|reply| Command::Reject {
            call,
            status,
            reply,
        })
    }

    pub fn hangup(&self, call: CallId) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::Hangup { call, reply })
    }

    pub fn hold(&self, call: CallId) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::Hold {
            call,
            hold: true,
            reply,
        })
    }

    pub fn resume(&self, call: CallId) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::Hold {
            call,
            hold: false,
            reply,
        })
    }

    pub fn send_dtmf(
        &self,
        call: CallId,
        digits: &str,
        mode: impl Into<Option<DtmfMode>>,
    ) -> Result<Reply<()>, EngineError> {
        let digits = prepare_digits(digits)?;
        let mode = mode.into();
        self.submit(|reply| Command::SendDtmf {
            call,
            digits,
            mode,
            reply,
        })
    }

    pub fn transfer_blind(&self, call: CallId, target_uri: &str) -> Result<Reply<()>, EngineError> {
        let target = prepare_target(target_uri)?;
        self.submit(|reply| Command::TransferBlind {
            call,
            target,
            reply,
        })
    }

    pub fn transfer_attended(&self, call: CallId, other: CallId) -> Result<Reply<()>, EngineError> {
        if call == other {
            return Err(EngineError::InvalidArgument(
                "a call cannot be transferred to itself",
            ));
        }
        self.submit(|reply| Command::TransferAttended { call, other, reply })
    }

    pub fn accept_transfer(&self, id: TransferId) -> Result<Reply<CallId>, EngineError> {
        self.submit(|reply| Command::AcceptTransfer { id, reply })
    }

    pub fn reject_transfer(&self, id: TransferId, status: u16) -> Result<Reply<()>, EngineError> {
        reject_status(status)?;
        self.submit(|reply| Command::RejectTransfer { id, status, reply })
    }

    pub fn snapshot(&self) -> Result<Reply<Snapshot>, EngineError> {
        self.submit(|reply| Command::Snapshot { reply })
    }

    pub fn set_audio_device(
        &self,
        role: AudioRole,
        device: &AudioDevice,
    ) -> Result<Reply<()>, EngineError> {
        let device = self.audio.device(role, device)?;
        self.submit(|reply| Command::SetAudioDevice {
            role,
            device,
            reply,
        })
    }

    pub fn set_mute(&self, call: CallId, muted: bool) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::SetMute { call, muted, reply })
    }

    pub fn network_changed(&self) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::NetworkChanged { reply })
    }

    pub fn set_audio_session(&self, active: bool) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::AudioSession { active, reply })
    }

    pub fn pause_registrations(&self) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::PauseRegistrations {
            paused: true,
            reply,
        })
    }

    pub fn resume_registrations(&self) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::PauseRegistrations {
            paused: false,
            reply,
        })
    }

    pub fn set_registration(&self, account: AccountId, on: bool) -> Result<Reply<()>, EngineError> {
        self.submit(|reply| Command::SetRegistration { account, on, reply })
    }

    pub fn shutdown(&self) -> impl Future<Output = ()> + Send + 'static {
        self.shared.request_stop(StopKind::Requested);
        let mut stopped = self.stopped.clone();
        let shared = Arc::clone(&self.shared);
        async move {
            if stopped.wait_for(|done| *done).await.is_err() {
                debug_assert!(shared.is_done(), "engine signal dropped before it stopped");
            }
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.is_done()
    }

    fn submit<T>(
        &self,
        build: impl FnOnce(Responder<T>) -> Command,
    ) -> Result<Reply<T>, EngineError> {
        if !self.shared.accepting.load(Ordering::SeqCst) {
            return Err(EngineError::Stopped);
        }
        let (reply, receiver) = oneshot::channel();
        match self.commands.try_send(build(reply)) {
            Ok(()) => {
                self.shared.wake();
                Ok(Reply { receiver })
            }
            Err(TrySendError::Full(_)) => Err(EngineError::Busy),
            Err(TrySendError::Disconnected(_)) => Err(EngineError::Stopped),
        }
    }

    #[cfg(test)]
    pub(crate) fn submit_test(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), EngineError> {
        match self.commands.try_send(Command::Test(job)) {
            Ok(()) => {
                self.shared.wake();
                Ok(())
            }
            Err(TrySendError::Full(_)) => Err(EngineError::Busy),
            Err(TrySendError::Disconnected(_)) => Err(EngineError::Stopped),
        }
    }

    #[cfg(test)]
    pub(crate) fn thread_finished(&self) -> bool {
        let deadline = Instant::now() + THREAD_EXIT_WAIT;
        loop {
            let finished = self
                .thread
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_none_or(JoinHandle::is_finished);
            if finished || Instant::now() >= deadline {
                return finished;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(test)]
    pub(crate) fn missed_wakeups(&self) -> u64 {
        self.shared.missed_wakeups.load(Ordering::Relaxed)
    }
}

impl Drop for SipEngine {
    fn drop(&mut self) {
        self.shared.request_stop(StopKind::Dropped);
        if runtime::on_engine_thread() {
            return;
        }
        let done = self.shared.wait_done(DROP_WAIT);
        let thread = self
            .thread
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let (true, Some(thread)) = (done, thread) {
            join_engine_thread(thread);
        }
    }
}

fn join_engine_thread(thread: JoinHandle<()>) {
    let joined = thread.join();
    debug_assert!(joined.is_ok(), "the engine thread panicked");
}

#[cfg(test)]
pub(crate) mod lost_wake {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static PENDING: AtomicUsize = AtomicUsize::new(0);

    pub(crate) fn arm(count: usize) {
        PENDING.store(count, Ordering::SeqCst);
    }

    pub(super) fn take() -> bool {
        PENDING
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
    }
}

#[cfg(not(test))]
mod lost_wake {
    pub(super) fn take() -> bool {
        false
    }
}
