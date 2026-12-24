use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::io::{self, Write as _};
use std::mem::MaybeUninit;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::panic::{self, AssertUnwindSafe};
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

#[cfg(any(test, not(target_os = "ios")))]
use base64::Engine as _;
use hail_sip_sys::{EngineLease, INSTANCE_MODULE, LeaseError, ffi};
use tokio::sync::{broadcast, watch};

use crate::config::{
    DtmfMode, Instance, MAX_ACCOUNTS, MAX_CALLS, MAX_PENDING_TRANSFERS, PreparedAccount,
    PreparedEngine, TlsTrust, dtmf_digit, prepare_refer_target, prepare_target, reject_status,
    status_phrase,
};
use crate::engine::{AccountId, CallId, Command, Shared, StopKind, TransferId, Waker, answer};
use crate::error::{EngineError, Limit, Operation, Stage, check, check_start};
use crate::event::{
    AccountSummary, CallDirection, CallPhase, CallState, CallSummary, EngineEvent,
    RegistrationState, Snapshot, StopReason, TerminationReason, TransferRequestSummary,
    TransferState,
};
use crate::reason;
use crate::retry::{self, Retry};
use crate::uri::MAX_URI_LEN;

mod audio;
mod audio_session;
mod mute;
mod network;
mod registrations;
mod trust;

#[cfg(test)]
pub(crate) use audio::configured;
use audio::{AudioFallback, AudioRoutes};
use registrations::Registrations;
pub(crate) use trust::Verifier;
use trust::{current_tls, install_platform};

const BACKSTOP_MS: u64 = 1_000;
const MAX_TEXT_CHARS: usize = 256;
const MAX_COMMANDS_PER_WAKE: usize = 64;
const MAX_LIST_WALK: usize = 4_096;
const TIMER_TAG: &CStr = c"hail-sip";
const PROBE_WAIT: Duration = Duration::from_secs(5);
const DTMF_STEP_MS: u64 = 120;
const MAX_QUEUED_DIGITS: usize = 64;
const TRANSFERRED_TEXT: &str = "Call transfered";
const NOTIFY_FORMAT: &CStr = c"%s";
const TRANSFERRED_HANGUP_DELAY: Duration = Duration::from_secs(1);

thread_local! {
    static ENGINE_THREAD: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn on_engine_thread() -> bool {
    ENGINE_THREAD.try_with(Cell::get).unwrap_or(false)
}

pub(crate) struct Setup {
    pub(crate) prepared: PreparedEngine,
    pub(crate) commands: Receiver<Command>,
    pub(crate) events: broadcast::Sender<EngineEvent>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) ready: Sender<Result<(), EngineError>>,
    pub(crate) stopped: watch::Sender<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Callback {
    Wake = 1,
    Event = 2,
    Exit = 3,
    Timer = 4,
    Dtmf = 5,
}

pub(crate) fn run(setup: Setup) {
    let Setup {
        prepared,
        commands,
        events,
        shared,
        ready,
        stopped,
    } = setup;
    let _done = DoneSignal {
        shared: Arc::clone(&shared),
        stopped,
    };
    let fallback = events.clone();
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        run_engine(&prepared, commands, events, shared, &ready)
    }));
    if outcome.is_err() {
        send_ready(&ready, Err(EngineError::Internal));
        publish(
            &fallback,
            EngineEvent::EngineStopped {
                reason: StopReason::Fault,
            },
        );
    }
}

fn run_engine(
    prepared: &PreparedEngine,
    commands: Receiver<Command>,
    events: broadcast::Sender<EngineEvent>,
    shared: Arc<Shared>,
    ready: &Sender<Result<(), EngineError>>,
) {
    let lease = match EngineLease::acquire(PROBE_WAIT) {
        Ok(lease) => lease,
        Err(LeaseError::ProbeRunning) => {
            send_ready(ready, Err(EngineError::ProbeRunning));
            return;
        }
        Err(_) => {
            send_ready(ready, Err(EngineError::AlreadyRunning));
            return;
        }
    };
    let _thread = ThreadMark::enter();
    let ctx = Box::new(EngineCtx::new(
        shared,
        commands,
        events,
        Timeouts {
            transfer_request: prepared.transfer_request_timeout,
            transfer_outcome: prepared.transfer_outcome_timeout,
            hold_outcome: prepared.hold_outcome_timeout,
        },
        AudioRoutes::new(prepared.audio.clone()),
    ));
    let reason = {
        let mut runtime = Runtime::new(&ctx, &lease);
        if let Err(error) = runtime.start(prepared) {
            drop(runtime);
            ctx.finish(StopReason::Fault);
            drop(ctx);
            drop(lease);
            send_ready(ready, Err(error));
            return;
        }
        if !send_ready(ready, Ok(())) {
            ctx.shared.request_stop(StopKind::Dropped);
        }
        runtime.run_loop()
    };
    ctx.finish(reason);
    drop(ctx);
    drop(lease);
}

fn send_ready(ready: &Sender<Result<(), EngineError>>, result: Result<(), EngineError>) -> bool {
    ready.send(result).is_ok()
}

fn publish(events: &broadcast::Sender<EngineEvent>, event: EngineEvent) -> usize {
    events.send(event).unwrap_or(0)
}

struct DoneSignal {
    shared: Arc<Shared>,
    stopped: watch::Sender<bool>,
}

impl Drop for DoneSignal {
    fn drop(&mut self) {
        self.shared.mark_done();
        self.stopped.send_replace(true);
    }
}

struct ThreadMark;

impl ThreadMark {
    fn enter() -> ThreadMark {
        ENGINE_THREAD.with(|flag| flag.set(true));
        ThreadMark
    }
}

impl Drop for ThreadMark {
    fn drop(&mut self) {
        ENGINE_THREAD.with(|flag| flag.set(false));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Incoming,
    Outgoing,
    Ringing,
    Early,
    Established,
}

impl Phase {
    fn public(self) -> CallPhase {
        match self {
            Phase::Incoming => CallPhase::Incoming,
            Phase::Outgoing => CallPhase::Calling,
            Phase::Ringing => CallPhase::Ringing,
            Phase::Early => CallPhase::EarlyMedia,
            Phase::Established => CallPhase::Established,
        }
    }

    fn state(self) -> Option<CallState> {
        match self {
            Phase::Incoming => None,
            Phase::Outgoing => Some(CallState::Calling),
            Phase::Ringing => Some(CallState::Ringing),
            Phase::Early => Some(CallState::EarlyMedia),
            Phase::Established => Some(CallState::Established),
        }
    }
}

#[derive(Debug, Clone)]
struct Ending {
    reason: TerminationReason,
    sip_status: Option<u16>,
}

struct AccountEntry {
    ua: NonNull<ffi::Ua>,
    registration: Option<RegistrationState>,
    aor: String,
    tls: bool,
    dtmf_mode: DtmfMode,
    retry: Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DtmfStep {
    Idle,
    Pressed(DtmfMode),
    Cooling,
}

struct DtmfQueue {
    pending: VecDeque<(u8, DtmfMode)>,
    step: DtmfStep,
}

impl DtmfQueue {
    fn active(&self) -> bool {
        self.step != DtmfStep::Idle || !self.pending.is_empty()
    }

    fn clear(&mut self) {
        self.pending.clear();
        self.step = DtmfStep::Idle;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Referral {
    None,
    Pending(Instant),
    Expired,
}

#[derive(Debug, Clone, Copy)]
struct TransferLink {
    original: CallId,
    ringing: bool,
}

struct CallEntry {
    call: NonNull<ffi::Call>,
    account: AccountId,
    phase: Phase,
    ending: Option<Ending>,
    direction: CallDirection,
    peer: String,
    started: SystemTime,
    local_hold: bool,
    remote_hold: bool,
    hold_offer: Option<HoldOffer>,
    stalled_offer: Option<bool>,
    dtmf: DtmfQueue,
    referral: Referral,
    replacement: Option<CallId>,
    transfer_of: Option<TransferLink>,
    hangup_at: Option<Instant>,
    audio_fallback: AudioFallback,
    muted: bool,
}

#[derive(Debug, Clone, Copy)]
struct HoldOffer {
    hold: bool,
    deadline: Instant,
}

struct PendingTransfer {
    call: CallId,
    target: CString,
    deadline: Instant,
}

impl CallEntry {
    fn new(
        call: NonNull<ffi::Call>,
        account: AccountId,
        phase: Phase,
        direction: CallDirection,
        peer: String,
    ) -> CallEntry {
        CallEntry {
            call,
            account,
            phase,
            ending: None,
            direction,
            peer,
            started: SystemTime::now(),
            local_hold: false,
            remote_hold: false,
            hold_offer: None,
            stalled_offer: None,
            dtmf: DtmfQueue {
                pending: VecDeque::new(),
                step: DtmfStep::Idle,
            },
            referral: Referral::None,
            replacement: None,
            transfer_of: None,
            hangup_at: None,
            audio_fallback: AudioFallback::default(),
            muted: false,
        }
    }
}

struct Connecting {
    call: CallId,
    account: AccountId,
    peer: String,
    bound: bool,
    closed: bool,
}

#[derive(Default)]
struct State {
    next_id: u64,
    accounts: BTreeMap<AccountId, AccountEntry>,
    calls: BTreeMap<CallId, CallEntry>,
    connecting: Option<Connecting>,
    transfers: BTreeMap<TransferId, PendingTransfer>,
}

impl State {
    fn allocate_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn account_by_ua(&self, ua: *mut ffi::Ua) -> Option<AccountId> {
        self.accounts
            .iter()
            .find(|(_, entry)| entry.ua.as_ptr() == ua)
            .map(|(id, _)| *id)
    }

    fn call_by_ptr(&self, call: NonNull<ffi::Call>) -> Option<CallId> {
        self.calls
            .iter()
            .find(|(_, entry)| entry.call == call)
            .map(|(id, _)| *id)
    }
}

pub(crate) struct EngineCtx {
    shared: Arc<Shared>,
    commands: Receiver<Command>,
    events: broadcast::Sender<EngineEvent>,
    state: RefCell<State>,
    stopping: Cell<StopKind>,
    fault: Cell<bool>,
    backstop: UnsafeCell<ffi::Tmr>,
    deadline: UnsafeCell<ffi::Tmr>,
    dtmf: UnsafeCell<ffi::Tmr>,
    dtmf_armed: Cell<bool>,
    timeouts: Timeouts,
    audio: AudioRoutes,
    network_pending: Cell<bool>,
    network_retry: Cell<Retry>,
    registrations: Registrations,
    verifier: Cell<Option<Verifier>>,
}

#[derive(Debug, Clone, Copy)]
struct Timeouts {
    transfer_request: Duration,
    transfer_outcome: Duration,
    hold_outcome: Duration,
}

impl EngineCtx {
    fn new(
        shared: Arc<Shared>,
        commands: Receiver<Command>,
        events: broadcast::Sender<EngineEvent>,
        timeouts: Timeouts,
        audio: AudioRoutes,
    ) -> EngineCtx {
        EngineCtx {
            shared,
            commands,
            events,
            state: RefCell::new(State::default()),
            stopping: Cell::new(StopKind::None),
            fault: Cell::new(false),
            backstop: UnsafeCell::new(ffi::Tmr::zeroed()),
            deadline: UnsafeCell::new(ffi::Tmr::zeroed()),
            dtmf: UnsafeCell::new(ffi::Tmr::zeroed()),
            dtmf_armed: Cell::new(false),
            timeouts,
            audio,
            network_pending: Cell::new(false),
            network_retry: Cell::new(Retry::default()),
            registrations: Registrations::default(),
            verifier: Cell::new(None),
        }
    }

    fn as_arg(&self) -> *mut c_void {
        ptr::from_ref(self).cast_mut().cast()
    }

    fn emit(&self, event: EngineEvent) -> usize {
        publish(&self.events, event)
    }

    fn on_fault(&self) {
        self.fault.set(true);
        unsafe { ffi::re_cancel() };
    }

    fn stop_reason(&self) -> StopReason {
        if self.fault.get() {
            return StopReason::Fault;
        }
        match self.stopping.get() {
            StopKind::Dropped => StopReason::Dropped,
            StopKind::None | StopKind::Requested => StopReason::Requested,
        }
    }

    fn init_timers(&self) {
        unsafe {
            ffi::tmr_init(self.backstop.get());
            ffi::tmr_init(self.deadline.get());
            ffi::tmr_init(self.dtmf.get());
        }
        self.start_timer(&self.backstop, BACKSTOP_MS, on_backstop);
    }

    fn cancel_timers(&self) {
        unsafe {
            ffi::tmr_cancel(self.backstop.get());
            ffi::tmr_cancel(self.deadline.get());
            ffi::tmr_cancel(self.dtmf.get());
        }
        self.dtmf_armed.set(false);
    }

    fn start_timer(&self, timer: &UnsafeCell<ffi::Tmr>, delay_ms: u64, handler: ffi::TmrH) {
        unsafe {
            ffi::tmr_start_dbg(
                timer.get(),
                delay_ms,
                Some(handler),
                self.as_arg(),
                TIMER_TAG.as_ptr(),
                0,
            );
        }
    }

    fn on_wake(&self) {
        self.shared.clear_wake();
        self.service();
    }

    fn on_backstop(&self) {
        self.start_timer(&self.backstop, BACKSTOP_MS, on_backstop);
        self.settle_holds();
        self.expire_referrals();
        self.expire_transfer_requests();
        self.hang_up_transferred_calls();
        let now = Instant::now();
        self.retry_registrations(now);
        self.apply_network_change(now);
        self.shared.clear_wake();
        self.service();
    }

    fn on_deadline(&self) {
        unsafe { ffi::re_cancel() };
    }

    fn on_sip_exit(&self) {
        if self.stopping.get() != StopKind::None {
            unsafe { ffi::re_cancel() };
        }
    }

    fn service(&self) {
        for _ in 0..MAX_COMMANDS_PER_WAKE {
            self.check_stop();
            let Ok(command) = self.commands.try_recv() else {
                return;
            };
            if self.stopping.get() != StopKind::None || self.fault.get() {
                command.refuse(EngineError::Stopped);
            } else {
                self.execute(command);
            }
        }
        self.shared.wake();
    }

    fn check_stop(&self) {
        let requested = self.shared.stop_request();
        let current = self.stopping.get();
        if requested <= current {
            return;
        }
        self.stopping.set(requested);
        if current != StopKind::None {
            return;
        }
        self.shared.set_accepting(false);
        self.end_calls(None, TerminationReason::EngineShutdown);
        let accounts: Vec<AccountId> = self.state.borrow().accounts.keys().copied().collect();
        for account in accounts {
            self.remove_account(account, TerminationReason::EngineShutdown);
        }
        let grace = u64::try_from(requested.grace().as_millis()).unwrap_or(u64::MAX);
        self.start_timer(&self.deadline, grace, on_deadline);
        unsafe { ffi::ua_stop_all(false) };
    }

    fn execute(&self, command: Command) {
        match command {
            Command::RegisterAccount { account, reply } => {
                if !reply.is_closed() {
                    answer(reply, self.register_account(&account));
                }
            }
            Command::UnregisterAccount { account, reply } => {
                answer(reply, self.unregister_account(account));
            }
            Command::UpdateAccount {
                account,
                config,
                reply,
            } => {
                if !reply.is_closed() {
                    answer(reply, self.update_account(account, &config));
                }
            }
            Command::Call {
                account,
                target,
                reply,
            } => {
                if !reply.is_closed() {
                    answer(reply, self.place_call(account, &target));
                }
            }
            Command::Answer { call, reply } => {
                if !reply.is_closed() {
                    answer(reply, self.answer_call(call));
                }
            }
            Command::Reject {
                call,
                status,
                reply,
            } => {
                answer(reply, self.reject_call(call, status));
            }
            Command::Hangup { call, reply } => {
                answer(reply, self.hangup_call(call));
            }
            Command::Hold { call, hold, reply } => {
                if !reply.is_closed() {
                    answer(reply, self.hold_call(call, hold));
                }
            }
            Command::SendDtmf {
                call,
                digits,
                mode,
                reply,
            } => {
                if !reply.is_closed() {
                    answer(reply, self.queue_dtmf(call, &digits, mode));
                }
            }
            Command::TransferBlind {
                call,
                target,
                reply,
            } => {
                if !reply.is_closed() {
                    answer(reply, self.transfer_blind(call, &target));
                }
            }
            Command::TransferAttended { call, other, reply } => {
                if !reply.is_closed() {
                    answer(reply, self.transfer_attended(call, other));
                }
            }
            Command::AcceptTransfer { id, reply } => {
                if !reply.is_closed() {
                    answer(reply, self.accept_transfer(id));
                }
            }
            Command::RejectTransfer { id, status, reply } => {
                answer(reply, self.reject_transfer(id, status));
            }
            Command::Snapshot { reply } => {
                if !reply.is_closed() {
                    answer(reply, Ok(self.snapshot()));
                }
            }
            Command::SetAudioDevice {
                role,
                device,
                reply,
            } => {
                answer(reply, self.set_audio_device(role, &device));
            }
            Command::SetMute { call, muted, reply } => {
                answer(reply, self.set_mute(call, muted));
            }
            Command::NetworkChanged { reply } => {
                answer(reply, self.network_changed());
            }
            Command::AudioSession { active, reply } => {
                answer(reply, self.set_audio_session(active));
            }
            Command::PauseRegistrations { paused, reply } => {
                answer(reply, self.pause_registrations(paused));
            }
            Command::SetRegistration { account, on, reply } => {
                answer(reply, self.set_registration(account, on));
            }
            #[cfg(test)]
            Command::Test(job) => job(),
        }
    }

    fn register_account(&self, prepared: &PreparedAccount) -> Result<AccountId, EngineError> {
        if self.state.borrow().accounts.len() >= MAX_ACCOUNTS {
            return Err(EngineError::LimitExceeded(Limit::Accounts));
        }
        let ua = create_user_agent(prepared)?;
        let account = {
            let mut state = self.state.borrow_mut();
            let account = AccountId(state.allocate_id());
            state.accounts.insert(
                account,
                AccountEntry {
                    ua,
                    registration: None,
                    aor: prepared.aor.clone(),
                    tls: prepared.tls,
                    dtmf_mode: prepared.dtmf_mode,
                    retry: Retry::default(),
                },
            );
            account
        };
        if let Err(error) = check(self.begin_registration(account, ua), Operation::Register) {
            self.remove_account(account, TerminationReason::AccountRemoved);
            return Err(error);
        }
        Ok(account)
    }

    fn unregister_account(&self, account: AccountId) -> Result<(), EngineError> {
        if !self.state.borrow().accounts.contains_key(&account) {
            return Err(EngineError::UnknownAccount);
        }
        self.remove_account(account, TerminationReason::AccountRemoved);
        Ok(())
    }

    fn update_account(
        &self,
        account: AccountId,
        prepared: &PreparedAccount,
    ) -> Result<(), EngineError> {
        {
            let state = self.state.borrow();
            if !state.accounts.contains_key(&account) {
                return Err(EngineError::UnknownAccount);
            }
            if state.calls.values().any(|call| call.account == account) {
                return Err(EngineError::InvalidState);
            }
        }
        let fresh = create_user_agent(prepared)?;
        let previous = {
            let mut state = self.state.borrow_mut();
            let Some(entry) = state.accounts.get_mut(&account) else {
                drop(state);
                destroy_user_agent(fresh);
                return Err(EngineError::UnknownAccount);
            };
            entry.registration = None;
            entry.retry = Retry::default();
            entry.aor.clone_from(&prepared.aor);
            entry.tls = prepared.tls;
            entry.dtmf_mode = prepared.dtmf_mode;
            std::mem::replace(&mut entry.ua, fresh)
        };
        destroy_user_agent(previous);
        self.emit(EngineEvent::Registration {
            account,
            state: RegistrationState::Unregistered,
        });
        if let Err(error) = check(self.start_registration(account, fresh), Operation::Register) {
            self.remove_account(account, TerminationReason::AccountRemoved);
            return Err(error);
        }
        Ok(())
    }

    fn remove_account(&self, account: AccountId, reason: TerminationReason) {
        self.end_calls(Some(account), reason);
        let entry = self.state.borrow_mut().accounts.remove(&account);
        let Some(entry) = entry else {
            return;
        };
        self.forget_registration(account);
        destroy_user_agent(entry.ua);
        self.emit(EngineEvent::Registration {
            account,
            state: RegistrationState::Unregistered,
        });
    }

    fn place_call(&self, account: AccountId, target: &CStr) -> Result<CallId, EngineError> {
        let (ua, call) = {
            let mut state = self.state.borrow_mut();
            let ua = state
                .accounts
                .get(&account)
                .ok_or(EngineError::UnknownAccount)?
                .ua;
            if state.calls.len() >= MAX_CALLS {
                return Err(EngineError::LimitExceeded(Limit::Calls));
            }
            let call = CallId(state.allocate_id());
            state.connecting = Some(Connecting {
                call,
                account,
                peer: target.to_string_lossy().into_owned(),
                bound: false,
                closed: false,
            });
            (ua, call)
        };
        let mut raw = ptr::null_mut();
        let code = unsafe {
            ffi::ua_connect(
                ua.as_ptr(),
                &mut raw,
                ptr::null(),
                target.as_ptr(),
                ffi::VIDMODE_OFF,
            )
        };
        let connecting = self.state.borrow_mut().connecting.take();
        let bound = connecting.as_ref().is_some_and(|c| c.bound);
        let closed = connecting.as_ref().is_some_and(|c| c.closed);
        if code != 0 {
            if bound && !closed {
                let removed = self.state.borrow_mut().calls.remove(&call);
                if removed.is_some() {
                    self.emit_terminated(
                        call,
                        TerminationReason::Failed,
                        None,
                        "call setup failed".to_owned(),
                    );
                }
            }
            return Err(EngineError::Sip {
                operation: Operation::Connect,
                code,
            });
        }
        if !bound {
            let Some(handle) = NonNull::new(raw) else {
                return Err(EngineError::Internal);
            };
            let peer = target.to_string_lossy().into_owned();
            self.state.borrow_mut().calls.insert(
                call,
                CallEntry::new(
                    handle,
                    account,
                    Phase::Outgoing,
                    CallDirection::Outgoing,
                    peer,
                ),
            );
            self.emit(EngineEvent::CallState {
                call,
                state: CallState::Calling,
            });
        }
        Ok(call)
    }

    fn call_target(
        &self,
        call: CallId,
    ) -> Result<(NonNull<ffi::Call>, NonNull<ffi::Ua>, Phase), EngineError> {
        let state = self.state.borrow();
        let entry = state.calls.get(&call).ok_or(EngineError::UnknownCall)?;
        let account = state
            .accounts
            .get(&entry.account)
            .ok_or(EngineError::Internal)?;
        Ok((entry.call, account.ua, entry.phase))
    }

    fn answer_call(&self, call: CallId) -> Result<(), EngineError> {
        let (handle, ua, phase) = self.call_target(call)?;
        if phase != Phase::Incoming {
            return Err(EngineError::InvalidState);
        }
        if !call_is_live(ua, handle) {
            self.forget_call(call);
            return Err(EngineError::UnknownCall);
        }
        self.before_media(call, handle);
        check(
            unsafe { ffi::ua_answer(ua.as_ptr(), handle.as_ptr(), ffi::VIDMODE_OFF) },
            Operation::Answer,
        )
    }

    fn reject_call(&self, call: CallId, status: u16) -> Result<(), EngineError> {
        let phrase = reject_status(status)?;
        let (handle, ua, phase) = self.call_target(call)?;
        if phase != Phase::Incoming {
            return Err(EngineError::InvalidState);
        }
        let ending = Ending {
            reason: TerminationReason::LocalReject,
            sip_status: Some(status),
        };
        self.end_call(call, handle, ua, ending, status, phrase.as_ptr());
        Ok(())
    }

    fn hangup_call(&self, call: CallId) -> Result<(), EngineError> {
        let (handle, ua, _) = self.call_target(call)?;
        let ending = Ending {
            reason: TerminationReason::LocalHangup,
            sip_status: None,
        };
        self.end_call(call, handle, ua, ending, 0, ptr::null());
        Ok(())
    }

    fn end_calls(&self, account: Option<AccountId>, reason: TerminationReason) {
        let targets: Vec<(CallId, NonNull<ffi::Call>, Option<NonNull<ffi::Ua>>)> = {
            let state = self.state.borrow();
            state
                .calls
                .iter()
                .filter(|(_, entry)| account.is_none_or(|id| entry.account == id))
                .map(|(id, entry)| {
                    let ua = state.accounts.get(&entry.account).map(|a| a.ua);
                    (*id, entry.call, ua)
                })
                .collect()
        };
        for (call, handle, ua) in targets {
            let ending = Ending {
                reason: reason.clone(),
                sip_status: None,
            };
            match ua {
                Some(ua) => self.end_call(call, handle, ua, ending, 0, ptr::null()),
                None => {
                    if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
                        entry.ending = Some(ending);
                    }
                    self.forget_call(call);
                }
            }
        }
    }

    fn end_call(
        &self,
        call: CallId,
        handle: NonNull<ffi::Call>,
        ua: NonNull<ffi::Ua>,
        ending: Ending,
        status: u16,
        phrase: *const c_char,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let Some(entry) = state.calls.get_mut(&call) else {
                return;
            };
            entry.ending = Some(ending);
        }
        if call_is_live(ua, handle) {
            unsafe { ffi::ua_hangup(ua.as_ptr(), handle.as_ptr(), status, phrase) };
        }
        self.forget_call(call);
    }

    fn forget_call(&self, call: CallId) {
        let removed = self.state.borrow_mut().calls.remove(&call);
        if let Some(entry) = removed {
            let ending = entry.ending.clone().unwrap_or(Ending {
                reason: TerminationReason::Failed,
                sip_status: None,
            });
            self.withdraw_transfer_request(call);
            self.emit_terminated(
                call,
                ending.reason,
                ending.sip_status,
                "the call no longer exists".to_owned(),
            );
            self.replacement_removed(&entry, ending.sip_status);
        }
    }

    fn replacement_removed(&self, entry: &CallEntry, status: Option<u16>) {
        if let Some(link) = entry.transfer_of {
            let status = status.filter(|status| *status >= 300).unwrap_or(503);
            self.transfer_failed(link.original, status);
        }
    }

    fn established_call(
        &self,
        call: CallId,
    ) -> Result<(NonNull<ffi::Call>, NonNull<ffi::Ua>), EngineError> {
        let (handle, ua, phase) = self.call_target(call)?;
        if phase != Phase::Established {
            return Err(EngineError::InvalidState);
        }
        if !call_is_live(ua, handle) {
            self.forget_call(call);
            return Err(EngineError::UnknownCall);
        }
        Ok((handle, ua))
    }

    fn hold_call(&self, call: CallId, hold: bool) -> Result<(), EngineError> {
        let (handle, _) = self.established_call(call)?;
        self.settle_hold(call, handle);
        if unsafe { ffi::call_is_onhold(handle.as_ptr()) } == hold {
            self.update_hold(call, Some(hold), None);
            return Ok(());
        }
        if !unsafe { ffi::call_refresh_allowed(handle.as_ptr()) } {
            return Err(if self.offer_stalled(call) {
                EngineError::InvalidState
            } else {
                EngineError::Busy
            });
        }
        let operation = if hold {
            Operation::Hold
        } else {
            Operation::Resume
        };
        let code = unsafe { ffi::call_hold(handle.as_ptr(), hold) };
        let offered = !unsafe { ffi::call_refresh_allowed(handle.as_ptr()) };
        if code != 0 && !offered {
            self.revert_hold(call, handle, hold);
            return check(code, operation);
        }
        let deadline = Instant::now() + self.timeouts.hold_outcome;
        if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
            entry.hold_offer = offered.then_some(HoldOffer { hold, deadline });
        }
        let held = unsafe { ffi::call_is_onhold(handle.as_ptr()) };
        self.update_hold(call, Some(held), None);
        check(code, operation)
    }

    fn offer_stalled(&self, call: CallId) -> bool {
        self.state
            .borrow()
            .calls
            .get(&call)
            .is_some_and(|entry| entry.stalled_offer.is_some())
    }

    fn settle_holds(&self) {
        let offered: Vec<CallId> = self
            .state
            .borrow()
            .calls
            .iter()
            .filter(|(_, entry)| entry.hold_offer.is_some() || entry.stalled_offer.is_some())
            .map(|(call, _)| *call)
            .collect();
        for call in offered {
            if let Ok((handle, ua, _)) = self.call_target(call)
                && call_is_live(ua, handle)
            {
                self.settle_hold(call, handle);
            }
        }
    }

    fn settle_hold(&self, call: CallId, handle: NonNull<ffi::Call>) {
        let allowed = unsafe { ffi::call_refresh_allowed(handle.as_ptr()) };
        let now = Instant::now();
        let (refused, given_up) = {
            let mut state = self.state.borrow_mut();
            let Some(entry) = state.calls.get_mut(&call) else {
                return;
            };
            if allowed {
                let attempted = entry
                    .hold_offer
                    .take()
                    .map(|offer| offer.hold)
                    .or(entry.stalled_offer.take());
                (attempted, false)
            } else if let Some(offer) = entry.hold_offer
                && offer.deadline <= now
            {
                entry.hold_offer = None;
                entry.stalled_offer = Some(offer.hold);
                (None, true)
            } else {
                (None, false)
            }
        };
        if let Some(attempted) = refused {
            self.revert_hold(call, handle, attempted);
        } else if given_up {
            let held = unsafe { ffi::call_is_onhold(handle.as_ptr()) };
            self.update_hold(call, Some(held), None);
        }
    }

    fn revert_hold(&self, call: CallId, handle: NonNull<ffi::Call>, attempted: bool) {
        if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
            entry.hold_offer = None;
            entry.stalled_offer = None;
        }
        unsafe { ffi::call_hold(handle.as_ptr(), !attempted) };
        let held = unsafe { ffi::call_is_onhold(handle.as_ptr()) };
        self.update_hold(call, Some(held), None);
    }

    fn update_hold(&self, call: CallId, local: Option<bool>, remote: Option<bool>) {
        let state = {
            let mut state = self.state.borrow_mut();
            let Some(entry) = state.calls.get_mut(&call) else {
                return;
            };
            let before = (entry.local_hold, entry.remote_hold);
            if let Some(local) = local {
                entry.local_hold = local;
            }
            if let Some(remote) = remote {
                entry.remote_hold = remote;
            }
            if before == (entry.local_hold, entry.remote_hold) {
                return;
            }
            hold_state(entry.local_hold, entry.remote_hold)
        };
        self.emit(EngineEvent::CallState { call, state });
    }

    fn queue_dtmf(
        &self,
        call: CallId,
        digits: &[u8],
        mode: Option<DtmfMode>,
    ) -> Result<(), EngineError> {
        self.established_call(call)?;
        {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let entry = state.calls.get_mut(&call).ok_or(EngineError::UnknownCall)?;
            let default = state
                .accounts
                .get(&entry.account)
                .ok_or(EngineError::Internal)?
                .dtmf_mode;
            if entry.dtmf.pending.len() + digits.len() > MAX_QUEUED_DIGITS {
                return Err(EngineError::LimitExceeded(Limit::DtmfQueue));
            }
            let mode = mode.unwrap_or(default);
            entry
                .dtmf
                .pending
                .extend(digits.iter().map(|digit| (*digit, mode)));
        }
        if !self.dtmf_armed.get() {
            self.arm_dtmf(0);
        }
        Ok(())
    }

    fn arm_dtmf(&self, delay_ms: u64) {
        self.dtmf_armed.set(true);
        self.start_timer(&self.dtmf, delay_ms, on_dtmf_timer);
    }

    fn on_dtmf(&self) {
        self.dtmf_armed.set(false);
        let calls: Vec<CallId> = self
            .state
            .borrow()
            .calls
            .iter()
            .filter(|(_, entry)| entry.dtmf.active())
            .map(|(call, _)| *call)
            .collect();
        let mut active = false;
        for call in calls {
            active |= self.step_dtmf(call);
        }
        if active {
            self.arm_dtmf(DTMF_STEP_MS);
        }
    }

    fn step_dtmf(&self, call: CallId) -> bool {
        let target = {
            let state = self.state.borrow();
            state.calls.get(&call).and_then(|entry| {
                state.accounts.get(&entry.account).map(|account| {
                    (
                        entry.call,
                        account.ua,
                        account.dtmf_mode,
                        entry.stalled_offer.is_some(),
                    )
                })
            })
        };
        let Some((handle, ua, default, stalled)) =
            target.filter(|(handle, ua, _, _)| call_is_live(*ua, *handle))
        else {
            self.drop_digits(call);
            return false;
        };
        let ready = digits_may_flow(handle, stalled);
        let action = {
            let mut state = self.state.borrow_mut();
            let Some(entry) = state.calls.get_mut(&call) else {
                return false;
            };
            match entry.dtmf.step {
                DtmfStep::Pressed(mode) => {
                    entry.dtmf.step = DtmfStep::Cooling;
                    Some((ffi::KEYCODE_REL, mode))
                }
                DtmfStep::Idle | DtmfStep::Cooling if entry.dtmf.pending.is_empty() => {
                    entry.dtmf.step = DtmfStep::Idle;
                    None
                }
                DtmfStep::Idle | DtmfStep::Cooling if !ready => {
                    entry.dtmf.step = DtmfStep::Idle;
                    return true;
                }
                DtmfStep::Idle | DtmfStep::Cooling => {
                    entry.dtmf.pending.pop_front().and_then(|(digit, mode)| {
                        entry.dtmf.step = DtmfStep::Pressed(mode);
                        c_char::try_from(digit).ok().map(|key| (key, mode))
                    })
                }
            }
        };
        let Some((key, mode)) = action else {
            return false;
        };
        let sent = send_digit(ua, handle, key, mode, default) == 0;
        if !sent {
            self.drop_digits(call);
        }
        sent
    }

    fn drop_digits(&self, call: CallId) {
        if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
            entry.dtmf.clear();
        }
    }

    fn transfer_blind(&self, call: CallId, target: &CStr) -> Result<(), EngineError> {
        let (handle, _) = self.established_call(call)?;
        self.ensure_no_referral(call)?;
        check(
            unsafe { ffi::call_transfer(handle.as_ptr(), target.as_ptr()) },
            Operation::Transfer,
        )?;
        self.transfer_started(call);
        Ok(())
    }

    fn transfer_attended(&self, call: CallId, other: CallId) -> Result<(), EngineError> {
        let (handle, _) = self.established_call(call)?;
        let (source, _) = self.established_call(other)?;
        self.ensure_no_referral(call)?;
        check_replaces_source(source)?;
        check(
            unsafe { ffi::call_replace_transfer(handle.as_ptr(), source.as_ptr()) },
            Operation::Transfer,
        )?;
        self.transfer_started(call);
        Ok(())
    }

    fn ensure_no_referral(&self, call: CallId) -> Result<(), EngineError> {
        let referring = self
            .state
            .borrow()
            .calls
            .get(&call)
            .is_some_and(|entry| entry.referral != Referral::None);
        if referring {
            return Err(EngineError::Busy);
        }
        Ok(())
    }

    fn expire_referrals(&self) {
        let now = Instant::now();
        let expired: Vec<CallId> = {
            let mut state = self.state.borrow_mut();
            state
                .calls
                .iter_mut()
                .filter(|(_, entry)| {
                    matches!(entry.referral, Referral::Pending(deadline) if deadline <= now)
                })
                .map(|(call, entry)| {
                    entry.referral = Referral::Expired;
                    *call
                })
                .collect()
        };
        for call in expired {
            self.emit(EngineEvent::TransferProgress {
                call,
                state: TransferState::Failed { status: None },
            });
        }
    }

    fn transfer_started(&self, call: CallId) {
        let deadline = Instant::now() + self.timeouts.transfer_outcome;
        if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
            entry.referral = Referral::Pending(deadline);
        }
        self.emit(EngineEvent::TransferProgress {
            call,
            state: TransferState::Trying,
        });
    }

    fn accept_transfer(&self, id: TransferId) -> Result<CallId, EngineError> {
        let request = self
            .state
            .borrow_mut()
            .transfers
            .remove(&id)
            .ok_or(EngineError::UnknownTransfer)?;
        let original = request.call;
        let account = self
            .state
            .borrow()
            .calls
            .get(&original)
            .map(|entry| entry.account)
            .ok_or(EngineError::UnknownTransfer)?;
        match self.place_call(account, &request.target) {
            Ok(replacement) => {
                let mut state = self.state.borrow_mut();
                if let Some(entry) = state.calls.get_mut(&replacement) {
                    entry.transfer_of = Some(TransferLink {
                        original,
                        ringing: false,
                    });
                }
                if let Some(entry) = state.calls.get_mut(&original) {
                    entry.replacement = Some(replacement);
                }
                Ok(replacement)
            }
            Err(error) => {
                self.transfer_failed(original, 503);
                Err(error)
            }
        }
    }

    fn reject_transfer(&self, id: TransferId, status: u16) -> Result<(), EngineError> {
        let request = self
            .state
            .borrow_mut()
            .transfers
            .remove(&id)
            .ok_or(EngineError::UnknownTransfer)?;
        let (handle, ua, _) = self.call_target(request.call)?;
        if !call_is_live(ua, handle) {
            self.forget_call(request.call);
            return Err(EngineError::UnknownCall);
        }
        check(notify_transfer(handle, status), Operation::Transfer)
    }

    fn hang_up_transferred_calls(&self) {
        let now = Instant::now();
        let due: Vec<CallId> = self
            .state
            .borrow()
            .calls
            .iter()
            .filter(|(_, entry)| entry.hangup_at.is_some_and(|at| at <= now))
            .map(|(call, _)| *call)
            .collect();
        for call in due {
            let Ok((handle, ua, _)) = self.call_target(call) else {
                continue;
            };
            let ending = Ending {
                reason: TerminationReason::Transferred,
                sip_status: None,
            };
            self.end_call(call, handle, ua, ending, 0, ptr::null());
        }
    }

    fn expire_transfer_requests(&self) {
        let now = Instant::now();
        let expired: Vec<(TransferId, CallId)> = {
            let mut state = self.state.borrow_mut();
            let ids: Vec<TransferId> = state
                .transfers
                .iter()
                .filter(|(_, request)| request.deadline <= now)
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter()
                .filter_map(|id| {
                    state
                        .transfers
                        .remove(&id)
                        .map(|request| (id, request.call))
                })
                .collect()
        };
        for (id, call) in expired {
            self.emit(EngineEvent::TransferRequestWithdrawn { call, id });
            self.transfer_failed(call, 603);
        }
    }

    fn transfer_failed(&self, original: CallId, status: u16) {
        let target = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let Some(entry) = state.calls.get_mut(&original) else {
                return;
            };
            entry.replacement = None;
            state
                .accounts
                .get(&entry.account)
                .map(|account| (entry.call, account.ua))
        };
        if let Some((handle, ua)) = target
            && call_is_live(ua, handle)
        {
            notify_transfer(handle, status);
        }
        self.emit(EngineEvent::TransferProgress {
            call: original,
            state: TransferState::Failed {
                status: Some(status),
            },
        });
    }

    fn emit_terminated(
        &self,
        call: CallId,
        reason: TerminationReason,
        sip_status: Option<u16>,
        detail: String,
    ) {
        self.emit(EngineEvent::CallState {
            call,
            state: CallState::Terminated {
                reason,
                sip_status,
                detail,
            },
        });
    }

    fn snapshot(&self) -> Snapshot {
        let state = self.state.borrow();
        Snapshot {
            accounts: state
                .accounts
                .iter()
                .map(|(account, entry)| AccountSummary {
                    account: *account,
                    aor: entry.aor.clone(),
                    registration: entry.registration.clone(),
                })
                .collect(),
            calls: state
                .calls
                .iter()
                .map(|(call, entry)| CallSummary {
                    call: *call,
                    account: entry.account,
                    direction: entry.direction,
                    phase: entry.phase.public(),
                    peer: entry.peer.clone(),
                    started: entry.started,
                    local_hold: entry.local_hold,
                    remote_hold: entry.remote_hold,
                    muted: entry.muted,
                })
                .collect(),
            transfer_requests: state
                .transfers
                .iter()
                .map(|(id, request)| TransferRequestSummary {
                    id: *id,
                    call: request.call,
                    target: request.target.to_string_lossy().into_owned(),
                })
                .collect(),
        }
    }

    fn on_event(&self, value: c_int, event: *mut ffi::Bevent) {
        match value {
            ffi::BEVENT_REGISTERING => {
                self.on_registration(event, |_| RegistrationState::Registering);
            }
            ffi::BEVENT_REGISTER_OK => {
                self.on_registration(event, |_| RegistrationState::Registered);
            }
            ffi::BEVENT_REGISTER_FAIL => {
                let detail = unsafe { event_text(event) };
                self.on_registration(event, |tls| RegistrationState::Failed {
                    reason: reason::registration_failure(&detail, tls),
                    detail,
                });
            }
            ffi::BEVENT_CALL_INCOMING => self.on_incoming(event),
            ffi::BEVENT_CALL_OUTGOING => self.on_progress(event, Phase::Outgoing),
            ffi::BEVENT_CALL_RINGING => self.on_progress(event, Phase::Ringing),
            ffi::BEVENT_CALL_PROGRESS => self.on_progress(event, Phase::Early),
            ffi::BEVENT_CALL_ESTABLISHED => self.on_progress(event, Phase::Established),
            ffi::BEVENT_CALL_CLOSED => self.on_closed(event),
            ffi::BEVENT_CALL_REMOTE_SDP => self.on_remote_sdp(event),
            ffi::BEVENT_CALL_DTMF_START => self.on_dtmf_received(event),
            ffi::BEVENT_CALL_TRANSFER => self.on_transfer_request(event),
            ffi::BEVENT_CALL_TRANSFER_FAILED => self.on_transfer_failed(event),
            _ => {}
        }
    }

    fn on_remote_sdp(&self, event: *mut ffi::Bevent) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        self.before_remote_media(handle);
        let offer = match unsafe { event_text(event) }.as_str() {
            "offer" => true,
            "answer" => false,
            _ => return,
        };
        if !offer {
            let mut state = self.state.borrow_mut();
            if let Some(call) = state.call_by_ptr(handle)
                && let Some(entry) = state.calls.get_mut(&call)
            {
                entry.hold_offer = None;
                entry.stalled_offer = None;
            }
        }
        let Some(direction) = remote_direction(handle) else {
            return;
        };
        let held = matches!(direction, ffi::SDP_RECVONLY | ffi::SDP_INACTIVE);
        let (call, remote) = {
            let state = self.state.borrow();
            let Some(call) = state.call_by_ptr(handle) else {
                return;
            };
            let Some(entry) = state.calls.get(&call) else {
                return;
            };
            if entry.phase != Phase::Established {
                return;
            }
            let remote = if offer {
                held
            } else {
                entry.remote_hold && held
            };
            (call, remote)
        };
        self.update_hold(call, None, Some(remote));
    }

    fn on_dtmf_received(&self, event: *mut ffi::Bevent) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        let text = unsafe { event_text(event) };
        let [digit] = text.as_bytes() else {
            return;
        };
        let digit = digit.to_ascii_uppercase();
        if !dtmf_digit(digit) {
            return;
        }
        let Some(call) = self.state.borrow().call_by_ptr(handle) else {
            return;
        };
        self.emit(EngineEvent::DtmfReceived {
            call,
            digit: char::from(digit),
        });
    }

    fn on_transfer_failed(&self, event: *mut ffi::Bevent) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        let text = unsafe { event_text(event) };
        let call = {
            let mut state = self.state.borrow_mut();
            let Some(call) = state.call_by_ptr(handle) else {
                return;
            };
            let Some(entry) = state.calls.get_mut(&call) else {
                return;
            };
            let referral = std::mem::replace(&mut entry.referral, Referral::None);
            if !matches!(referral, Referral::Pending(_)) {
                return;
            }
            call
        };
        let status = reason::status_code(&text).filter(|status| *status >= 300);
        self.emit(EngineEvent::TransferProgress {
            call,
            state: TransferState::Failed { status },
        });
    }

    fn on_transfer_request(&self, event: *mut ffi::Bevent) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        let target = unsafe { raw_event_text(event) }
            .ok_or(EngineError::InvalidArgument("target must be sip:user@host"))
            .and_then(|text| prepare_refer_target(&text));
        let call = self.state.borrow().call_by_ptr(handle);
        let superseded = call.is_some_and(|call| self.withdraw_transfer_request(call));
        match self.admit_transfer_request(call, target) {
            Ok((call, id, target)) => {
                self.emit(EngineEvent::TransferRequested { call, target, id });
            }
            Err(status) => {
                notify_transfer(handle, status);
                if let (Some(call), true) = (call, superseded) {
                    self.emit(EngineEvent::TransferProgress {
                        call,
                        state: TransferState::Failed {
                            status: Some(status),
                        },
                    });
                }
            }
        }
    }

    fn withdraw_transfer_request(&self, call: CallId) -> bool {
        let withdrawn: Vec<TransferId> = {
            let mut state = self.state.borrow_mut();
            let ids: Vec<TransferId> = state
                .transfers
                .iter()
                .filter(|(_, request)| request.call == call)
                .map(|(id, _)| *id)
                .collect();
            for id in &ids {
                state.transfers.remove(id);
            }
            ids
        };
        for id in &withdrawn {
            self.emit(EngineEvent::TransferRequestWithdrawn { call, id: *id });
        }
        !withdrawn.is_empty()
    }

    fn admit_transfer_request(
        &self,
        call: Option<CallId>,
        target: Result<CString, EngineError>,
    ) -> Result<(CallId, TransferId, String), u16> {
        let mut state = self.state.borrow_mut();
        let call = call.ok_or(481u16)?;
        let entry = state.calls.get(&call).ok_or(481u16)?;
        if entry.phase != Phase::Established || entry.replacement.is_some() {
            return Err(403);
        }
        let target = target.map_err(|_| 400u16)?;
        if state.transfers.len() >= MAX_PENDING_TRANSFERS {
            return Err(503);
        }
        let id = TransferId(state.allocate_id());
        let shown = target.to_string_lossy().into_owned();
        state.transfers.insert(
            id,
            PendingTransfer {
                call,
                target,
                deadline: Instant::now() + self.timeouts.transfer_request,
            },
        );
        Ok((call, id, shown))
    }

    fn on_registration(
        &self,
        event: *mut ffi::Bevent,
        make: impl FnOnce(bool) -> RegistrationState,
    ) {
        let ua = unsafe { ffi::bevent_get_ua(event) };
        let (account, registration) = {
            let mut state = self.state.borrow_mut();
            let Some(account) = state.account_by_ua(ua) else {
                return;
            };
            let Some(entry) = state.accounts.get_mut(&account) else {
                return;
            };
            let registration = if self.released(account) {
                RegistrationState::Unregistered
            } else {
                make(entry.tls)
            };
            match &registration {
                RegistrationState::Registered => entry.retry.restart(),
                RegistrationState::Failed { reason, .. } if retry::retries(reason) => {
                    entry.retry.failed(Instant::now());
                }
                RegistrationState::Failed { .. } => entry.retry.cancel(),
                _ => {}
            }
            if entry.registration.as_ref() == Some(&registration) {
                return;
            }
            entry.registration = Some(registration.clone());
            (account, registration)
        };
        self.emit(EngineEvent::Registration {
            account,
            state: registration,
        });
    }

    fn on_incoming(&self, event: *mut ffi::Bevent) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        let ua = unsafe { ffi::bevent_get_ua(event) };
        let peer = unsafe { copy_text(ffi::call_peeruri(handle.as_ptr())) }.unwrap_or_default();
        let display_name = unsafe { copy_text(ffi::call_peername(handle.as_ptr())) }
            .filter(|name| !name.is_empty());
        let (call, account) = {
            let mut state = self.state.borrow_mut();
            let Some(account) = state.account_by_ua(ua) else {
                return;
            };
            if state.call_by_ptr(handle).is_some() {
                return;
            }
            let call = CallId(state.allocate_id());
            state.calls.insert(
                call,
                CallEntry::new(
                    handle,
                    account,
                    Phase::Incoming,
                    CallDirection::Incoming,
                    peer.clone(),
                ),
            );
            (call, account)
        };
        self.emit(EngineEvent::IncomingCall {
            call,
            account,
            peer,
            display_name,
        });
    }

    fn on_progress(&self, event: *mut ffi::Bevent, phase: Phase) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        let call = {
            let mut state = self.state.borrow_mut();
            let call = match state.call_by_ptr(handle) {
                Some(call) => call,
                None => {
                    let Some(connecting) = state.connecting.as_mut() else {
                        return;
                    };
                    if phase != Phase::Outgoing || connecting.bound {
                        return;
                    }
                    connecting.bound = true;
                    let (call, account) = (connecting.call, connecting.account);
                    let peer = connecting.peer.clone();
                    state.calls.insert(
                        call,
                        CallEntry::new(handle, account, phase, CallDirection::Outgoing, peer),
                    );
                    drop(state);
                    self.emit(EngineEvent::CallState {
                        call,
                        state: CallState::Calling,
                    });
                    return;
                }
            };
            let Some(entry) = state.calls.get_mut(&call) else {
                return;
            };
            if entry.phase == phase {
                return;
            }
            entry.phase = phase;
            call
        };
        if let Some(state) = phase.state() {
            self.emit(EngineEvent::CallState { call, state });
        }
        self.advance_transfer(call, phase);
    }

    fn advance_transfer(&self, replacement: CallId, phase: Phase) {
        let (original, status) = {
            let mut state = self.state.borrow_mut();
            let Some(entry) = state.calls.get_mut(&replacement) else {
                return;
            };
            let Some(link) = entry.transfer_of.as_mut() else {
                return;
            };
            match phase {
                Phase::Established => {
                    let original = link.original;
                    entry.transfer_of = None;
                    (original, 200)
                }
                Phase::Ringing | Phase::Early if !link.ringing => {
                    link.ringing = true;
                    (link.original, 180)
                }
                _ => return,
            }
        };
        let target = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let Some(entry) = state.calls.get_mut(&original) else {
                return;
            };
            if status == 200 {
                entry.replacement = None;
                entry.ending = Some(Ending {
                    reason: TerminationReason::Transferred,
                    sip_status: None,
                });
                entry.hangup_at = Some(Instant::now() + TRANSFERRED_HANGUP_DELAY);
            }
            state
                .accounts
                .get(&entry.account)
                .map(|account| (entry.call, account.ua))
        };
        let Some((handle, ua)) = target else {
            return;
        };
        if call_is_live(ua, handle) {
            notify_transfer(handle, status);
        }
        if status == 200 {
            self.emit(EngineEvent::TransferProgress {
                call: original,
                state: TransferState::Succeeded,
            });
        } else {
            self.emit(EngineEvent::TransferProgress {
                call: original,
                state: TransferState::Ringing,
            });
        }
    }

    fn on_closed(&self, event: *mut ffi::Bevent) {
        let Some(handle) = NonNull::new(unsafe { ffi::bevent_get_call(event) }) else {
            return;
        };
        let text = unsafe { event_text(event) };
        let status = unsafe { ffi::call_scode(handle.as_ptr()) };
        let (call, entry) = {
            let mut state = self.state.borrow_mut();
            let Some(call) = state.call_by_ptr(handle) else {
                return;
            };
            let Some(entry) = state.calls.remove(&call) else {
                return;
            };
            if let Some(connecting) = state.connecting.as_mut()
                && connecting.call == call
            {
                connecting.closed = true;
            }
            (call, entry)
        };
        let sip_status = (status != 0).then_some(status);
        let transferred = entry.referral != Referral::None && text == TRANSFERRED_TEXT;
        let ending = match (&entry.ending, transferred) {
            (Some(ending), _) => ending.clone(),
            (None, true) => Ending {
                reason: TerminationReason::Transferred,
                sip_status: None,
            },
            (None, false) => Ending {
                reason: reason::termination(&text, sip_status),
                sip_status,
            },
        };
        if transferred {
            self.emit(EngineEvent::TransferProgress {
                call,
                state: TransferState::Succeeded,
            });
        }
        self.withdraw_transfer_request(call);
        self.emit_terminated(call, ending.reason, ending.sip_status, text);
        self.replacement_removed(&entry, sip_status);
    }

    fn prepare_teardown(&self) {
        let mut state = self.state.borrow_mut();
        for entry in state.calls.values_mut() {
            if entry.ending.is_none() {
                entry.ending = Some(Ending {
                    reason: TerminationReason::EngineShutdown,
                    sip_status: None,
                });
            }
        }
    }

    fn finish(&self, reason: StopReason) {
        self.shared.set_accepting(false);
        while let Ok(command) = self.commands.try_recv() {
            command.refuse(EngineError::Stopped);
        }
        let (calls, accounts) = {
            let mut state = self.state.borrow_mut();
            state.transfers.clear();
            let calls = std::mem::take(&mut state.calls);
            let accounts = std::mem::take(&mut state.accounts);
            (calls, accounts)
        };
        for (call, entry) in calls {
            let ending = entry.ending.unwrap_or(Ending {
                reason: TerminationReason::EngineShutdown,
                sip_status: None,
            });
            self.emit_terminated(call, ending.reason, ending.sip_status, String::new());
        }
        for account in accounts.into_keys() {
            self.emit(EngineEvent::Registration {
                account,
                state: RegistrationState::Unregistered,
            });
        }
        self.emit(EngineEvent::EngineStopped { reason });
    }
}

fn create_user_agent(prepared: &PreparedAccount) -> Result<NonNull<ffi::Ua>, EngineError> {
    let mut raw = ptr::null_mut();
    check(
        unsafe { ffi::ua_alloc(&mut raw, prepared.line.as_ptr()) },
        Operation::CreateAccount,
    )?;
    let ua = NonNull::new(raw).ok_or(EngineError::Internal)?;
    let account = unsafe { ffi::ua_account(ua.as_ptr()) };
    let code = if account.is_null() {
        libc::EINVAL
    } else {
        match unsafe { ffi::account_set_auth_user(account, prepared.auth_user.as_ptr()) } {
            0 => unsafe { ffi::account_set_auth_pass(account, prepared.password_ptr()) },
            code => code,
        }
    };
    if code != 0 {
        destroy_user_agent(ua);
        return Err(EngineError::Sip {
            operation: Operation::SetCredentials,
            code,
        });
    }
    Ok(ua)
}

fn destroy_user_agent(ua: NonNull<ffi::Ua>) {
    if !list_contains(unsafe { ffi::uag_list() }, ua.as_ptr().cast()) {
        return;
    }
    let remaining = unsafe { ffi::ua_destroy(ua.as_ptr()) };
    debug_assert_eq!(remaining, 0, "a module kept a reference to the user agent");
}

fn call_is_live(ua: NonNull<ffi::Ua>, call: NonNull<ffi::Call>) -> bool {
    list_contains(unsafe { ffi::uag_list() }, ua.as_ptr().cast())
        && list_contains(unsafe { ffi::ua_calls(ua.as_ptr()) }, call.as_ptr().cast())
}

fn list_contains(list: *mut ffi::List, item: *mut c_void) -> bool {
    if list.is_null() {
        return false;
    }
    let mut element = unsafe { ffi::list_head(list) };
    for _ in 0..MAX_LIST_WALK {
        if element.is_null() {
            return false;
        }
        let (data, next) = unsafe { ((*element).data, (*element).next) };
        if data == item {
            return true;
        }
        element = next;
    }
    false
}

unsafe fn copy_text(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let raw = unsafe { CStr::from_ptr(text) };
    Some(
        raw.to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TEXT_CHARS)
            .collect(),
    )
}

unsafe fn event_text(event: *mut ffi::Bevent) -> String {
    unsafe { copy_text(ffi::bevent_get_text(event)) }.unwrap_or_default()
}

unsafe fn raw_event_text(event: *mut ffi::Bevent) -> Option<String> {
    let text = unsafe { ffi::bevent_get_text(event) };
    if text.is_null() {
        return None;
    }
    let raw = unsafe { CStr::from_ptr(text) }.to_bytes();
    if raw.len() > MAX_TEXT_CHARS {
        return None;
    }
    std::str::from_utf8(raw).ok().map(str::to_owned)
}

unsafe fn bounded_text(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let raw = unsafe { CStr::from_ptr(text) }.to_bytes();
    if raw.len() > MAX_URI_LEN {
        return None;
    }
    std::str::from_utf8(raw).ok().map(str::to_owned)
}

fn check_replaces_source(call: NonNull<ffi::Call>) -> Result<(), EngineError> {
    let peer = unsafe { bounded_text(ffi::call_peeruri(call.as_ptr())) };
    let id = unsafe { bounded_text(ffi::call_id(call.as_ptr())) };
    let safe_peer = peer.as_deref().is_some_and(safe_peer_uri);
    let safe_id = id.is_some_and(|id| !id.is_empty() && id.bytes().all(call_id_byte));
    if safe_peer && safe_id {
        Ok(())
    } else {
        Err(EngineError::InvalidTarget)
    }
}

fn safe_peer_uri(peer: &str) -> bool {
    let (base, params) = peer.split_once(';').unwrap_or((peer, ""));
    prepare_target(base).is_ok()
        && (params.is_empty()
            || params
                .split(';')
                .all(|param| !param.is_empty() && param.bytes().all(uri_param_byte)))
}

fn uri_param_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'+' | b'=' | b':' | b'[' | b']'
        )
}

fn call_id_byte(b: u8) -> bool {
    (uri_param_byte(b) && b != b'=') || matches!(b, b'(' | b')' | b'@' | b'/' | b'$')
}

fn hold_state(local: bool, remote: bool) -> CallState {
    if local || remote {
        CallState::Held { local, remote }
    } else {
        CallState::Established
    }
}

fn digits_may_flow(call: NonNull<ffi::Call>, stalled: bool) -> bool {
    unsafe {
        (stalled || ffi::call_refresh_allowed(call.as_ptr())) && !ffi::call_is_onhold(call.as_ptr())
    }
}

fn dtmf_mode_value(mode: DtmfMode) -> c_int {
    match mode {
        DtmfMode::Rfc4733 => ffi::DTMFMODE_RTP_EVENT,
        DtmfMode::SipInfo => ffi::DTMFMODE_SIP_INFO,
        DtmfMode::Auto => ffi::DTMFMODE_AUTO,
    }
}

fn send_digit(
    ua: NonNull<ffi::Ua>,
    call: NonNull<ffi::Call>,
    key: c_char,
    mode: DtmfMode,
    default: DtmfMode,
) -> c_int {
    let account = unsafe { ffi::ua_account(ua.as_ptr()) };
    if account.is_null() {
        return libc::EINVAL;
    }
    let selected = unsafe { ffi::account_set_dtmfmode(account, dtmf_mode_value(mode)) };
    if selected != 0 {
        return selected;
    }
    let sent = unsafe { ffi::call_send_digit(call.as_ptr(), key) };
    let restored = unsafe { ffi::account_set_dtmfmode(account, dtmf_mode_value(default)) };
    if sent != 0 { sent } else { restored }
}

fn notify_transfer(call: NonNull<ffi::Call>, status: u16) -> c_int {
    let phrase = status_phrase(status);
    unsafe {
        ffi::call_notify_sipfrag(
            call.as_ptr(),
            status,
            NOTIFY_FORMAT.as_ptr(),
            phrase.as_ptr(),
        )
    }
}

fn remote_direction(call: NonNull<ffi::Call>) -> Option<c_int> {
    let audio = unsafe { ffi::call_audio(call.as_ptr()) };
    if audio.is_null() {
        return None;
    }
    let stream = unsafe { ffi::audio_strm(audio) };
    if stream.is_null() {
        return None;
    }
    let media = unsafe { ffi::stream_sdpmedia(stream) };
    if media.is_null() {
        return None;
    }
    Some(unsafe { ffi::sdp_media_rdir(media) })
}

unsafe fn dispatch(arg: *mut c_void, callback: Callback, handler: impl FnOnce(&EngineCtx)) {
    if arg.is_null() || !on_engine_thread() {
        return;
    }
    let ctx = unsafe { &*arg.cast::<EngineCtx>() };
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        inject::trip(callback);
        handler(ctx);
    }));
    if outcome.is_err() {
        ctx.on_fault();
    }
}

unsafe extern "C" fn on_wake(_id: c_int, _data: *mut c_void, arg: *mut c_void) {
    unsafe { dispatch(arg, Callback::Wake, EngineCtx::on_wake) };
}

unsafe extern "C" fn on_event(value: c_int, event: *mut ffi::Bevent, arg: *mut c_void) {
    unsafe { dispatch(arg, Callback::Event, |ctx| ctx.on_event(value, event)) };
}

unsafe extern "C" fn on_sip_exit(arg: *mut c_void) {
    unsafe { dispatch(arg, Callback::Exit, EngineCtx::on_sip_exit) };
}

unsafe extern "C" fn on_backstop(arg: *mut c_void) {
    unsafe { dispatch(arg, Callback::Timer, EngineCtx::on_backstop) };
}

unsafe extern "C" fn on_deadline(arg: *mut c_void) {
    unsafe { dispatch(arg, Callback::Timer, EngineCtx::on_deadline) };
}

unsafe extern "C" fn on_dtmf_timer(arg: *mut c_void) {
    unsafe { dispatch(arg, Callback::Dtmf, EngineCtx::on_dtmf) };
}

struct Runtime<'a> {
    ctx: &'a EngineCtx,
    lease: &'a EngineLease,
    log_level: Option<c_int>,
    sigpipe: Option<libc::sigaction>,
    libre: bool,
    conf: bool,
    baresip: bool,
    user_agents: bool,
    modules: bool,
    events: bool,
    exit_handler: bool,
    timers: bool,
    waker: bool,
}

impl<'a> Runtime<'a> {
    fn new(ctx: &'a EngineCtx, lease: &'a EngineLease) -> Runtime<'a> {
        Runtime {
            ctx,
            lease,
            log_level: None,
            sigpipe: None,
            libre: false,
            conf: false,
            baresip: false,
            user_agents: false,
            modules: false,
            events: false,
            exit_handler: false,
            timers: false,
            waker: false,
        }
    }

    fn start(&mut self, prepared: &PreparedEngine) -> Result<(), EngineError> {
        self.lease.clear_instance_id();
        self.log_level = Some(unsafe { ffi::log_level_get() });
        unsafe {
            ffi::log_level_set(ffi::LEVEL_WARN);
            ffi::log_enable_stdout(false);
        }
        self.sigpipe = Some(sigpipe_disposition()?);

        self.libre = true;
        check_start(unsafe { ffi::libre_init() }, Stage::LibreInit)?;

        self.conf = true;
        check_start(
            unsafe { ffi::conf_configure_buf(prepared.conf.as_ptr(), prepared.conf.len()) },
            Stage::Config,
        )?;

        self.baresip = true;
        check_start(
            unsafe { ffi::baresip_init(ffi::conf_config()) },
            Stage::BaresipInit,
        )?;
        #[cfg(target_os = "android")]
        check_start(unsafe { ffi::hail_sip_dns_start() }, Stage::BaresipInit)?;
        check_start(
            unsafe { ffi::hail_sip_collect_addresses() },
            Stage::BaresipInit,
        )?;

        self.user_agents = true;
        check_start(
            unsafe { ffi::ua_init(prepared.user_agent.as_ptr(), true, true, true) },
            Stage::UserAgents,
        )?;

        if let Some(instance) = &prepared.instance {
            write_instance_file(instance).map_err(|error| EngineError::Start {
                stage: Stage::InstanceId,
                code: error.raw_os_error().unwrap_or(libc::EIO),
            })?;
            check_start(
                unsafe { ffi::conf_path_set(instance.dir_text.as_ptr()) },
                Stage::InstanceId,
            )?;
        }

        self.modules = true;
        load_modules(prepared.instance.is_some())?;

        if let Some(trust) = &prepared.trust {
            let verifier = install_trust(trust, cfg!(target_os = "ios"))?;
            self.ctx.verifier.set(Some(verifier));
        }

        check_start(
            unsafe { ffi::hail_sip_listen_unhandled() },
            Stage::RequestListener,
        )?;

        self.events = true;
        check_start(
            unsafe { ffi::bevent_register(Some(on_event), self.ctx.as_arg()) },
            Stage::EventHandler,
        )?;

        self.exit_handler = true;
        unsafe { ffi::uag_set_exit_handler(Some(on_sip_exit), self.ctx.as_arg()) };

        self.timers = true;
        self.ctx.init_timers();

        let mut queue = ptr::null_mut();
        check_start(
            unsafe { ffi::mqueue_alloc(&mut queue, Some(on_wake), self.ctx.as_arg()) },
            Stage::MessageQueue,
        )?;
        let queue = NonNull::new(queue).ok_or(EngineError::Start {
            stage: Stage::MessageQueue,
            code: libc::ENOMEM,
        })?;
        self.ctx.shared.install_waker(Waker::new(queue));
        self.waker = true;

        self.ctx.shared.set_accepting(true);
        Ok(())
    }

    fn run_loop(&mut self) -> StopReason {
        let code = unsafe { ffi::re_main(None) };
        if code != 0 {
            self.ctx.fault.set(true);
        }
        self.ctx.stop_reason()
    }
}

impl Drop for Runtime<'_> {
    fn drop(&mut self) {
        let ctx = self.ctx;
        ctx.shared.set_accepting(false);
        if self.timers {
            ctx.cancel_timers();
        }
        if self.user_agents {
            ctx.prepare_teardown();
            unsafe {
                ffi::ua_stop_all(true);
                ffi::ua_close();
            }
        }
        self.lease.clear_instance_id();
        if self.exit_handler {
            unsafe { ffi::uag_set_exit_handler(None, ptr::null_mut()) };
        }
        if self.events {
            unsafe { ffi::bevent_unregister(Some(on_event)) };
        }
        if self.waker
            && let Some(waker) = ctx.shared.take_waker()
        {
            let released = unsafe { ffi::mem_deref(waker.into_raw().cast()) };
            debug_assert!(released.is_null(), "the command queue is still referenced");
        }
        if self.conf {
            unsafe { ffi::conf_close() };
        }
        if self.baresip {
            unsafe { ffi::baresip_close() };
        }
        if self.modules {
            unsafe { ffi::mod_close() };
        }
        if self.libre {
            unsafe {
                #[cfg(target_os = "android")]
                ffi::hail_sip_dns_stop();
                ffi::re_thread_async_close();
                ffi::libre_close();
            }
        }
        if let Some(previous) = self.sigpipe.take() {
            let code = unsafe { libc::sigaction(libc::SIGPIPE, &previous, ptr::null_mut()) };
            debug_assert_eq!(code, 0, "SIGPIPE disposition not restored");
        }
        if let Some(level) = self.log_level.take() {
            unsafe {
                ffi::log_level_set(level);
                ffi::log_enable_stdout(true);
            }
        }
    }
}

fn load_modules(with_instance: bool) -> Result<(), EngineError> {
    let invalid = |_| EngineError::Start {
        stage: Stage::Modules,
        code: libc::EINVAL,
    };
    let modules = hail_sip_sys::static_modules().map_err(invalid)?;
    for module in modules {
        if !with_instance && module.name().map_err(invalid)? == INSTANCE_MODULE {
            continue;
        }
        let mut handle = ptr::null_mut();
        check_start(
            unsafe { ffi::mod_add(&mut handle, module.export()) },
            Stage::Modules,
        )?;
    }
    Ok(())
}

pub(crate) fn install_trust(
    trust: &TlsTrust,
    platform_roots: bool,
) -> Result<Verifier, EngineError> {
    let verifier = Verifier::for_trust(trust, platform_roots);
    let Some(tls) = verifier.at_start(current_tls())? else {
        return Ok(verifier);
    };
    match (verifier, trust) {
        (Verifier::Platform, _) => install_platform(tls)?,
        (Verifier::Anchors, TlsTrust::CaFiles(files)) => {
            for file in files {
                if cfg!(target_os = "android") {
                    let pem = std::fs::read_to_string(file)
                        .map_err(|_| EngineError::TlsTrust("cannot read Android roots"))?;
                    let mut loaded = 0;
                    for cert in pem.split_inclusive("-----END CERTIFICATE-----") {
                        if cert.trim().is_empty() {
                            continue;
                        }
                        let data = CString::new(format!("{}\n", cert.trim()))
                            .map_err(|_| EngineError::TlsTrust("invalid Android root"))?;
                        if unsafe { ffi::tls_add_capem(tls.as_ptr(), data.as_ptr()) } == 0 {
                            loaded += 1;
                        }
                    }
                    if loaded == 0 {
                        return Err(EngineError::TlsTrust("no Android roots loaded"));
                    }
                    continue;
                }
                let path = file
                    .to_str()
                    .and_then(|text| CString::new(text).ok())
                    .ok_or(EngineError::TlsTrust("a CA file path is not valid"))?;
                let code =
                    unsafe { ffi::tls_add_cafile_path(tls.as_ptr(), path.as_ptr(), ptr::null()) };
                if code != 0 {
                    return Err(EngineError::TlsTrust("a CA file could not be loaded"));
                }
            }
        }
        (Verifier::Anchors, TlsTrust::SystemRoots) => load_system_roots(tls)?,
    }
    Ok(verifier)
}

#[cfg(not(target_os = "ios"))]
fn load_system_roots(tls: NonNull<ffi::Tls>) -> Result<(), EngineError> {
    let loaded = rustls_native_certs::load_native_certs();
    let mut added = 0usize;
    for certificate in &loaded.certs {
        let pem = pem_certificate(certificate.as_ref())?;
        if unsafe { ffi::tls_add_capem(tls.as_ptr().cast_const(), pem.as_ptr()) } == 0 {
            added += 1;
        }
    }
    if added == 0 {
        return Err(EngineError::TlsTrust(
            "no system root certificate could be loaded",
        ));
    }
    Ok(())
}

#[cfg(target_os = "ios")]
fn load_system_roots(_tls: NonNull<ffi::Tls>) -> Result<(), EngineError> {
    Err(EngineError::TlsTrust(
        "this OS has no system root store to load",
    ))
}

fn write_instance_file(instance: &Instance) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&instance.dir)?;
    let target = instance.dir.join("uuid");
    let staging = instance
        .dir
        .join(format!(".uuid.{}.tmp", std::process::id()));
    match fs::remove_file(&staging) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&staging)
        .and_then(|mut file| {
            file.write_all(instance.uuid.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&staging, &target));
    if written.is_err() && staging.exists() {
        fs::remove_file(&staging)?;
    }
    written
}

#[cfg(any(test, not(target_os = "ios")))]
pub(crate) fn pem_certificate(der: &[u8]) -> Result<CString, EngineError> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let mut pem = String::with_capacity(encoded.len() + encoded.len() / 64 + 64);
    pem.push_str("-----BEGIN CERTIFICATE-----\n");
    for line in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(line).map_err(|_| EngineError::Internal)?);
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    CString::new(pem).map_err(|_| EngineError::Internal)
}

fn sigpipe_disposition() -> Result<libc::sigaction, EngineError> {
    let mut current = MaybeUninit::<libc::sigaction>::zeroed();
    let code = unsafe { libc::sigaction(libc::SIGPIPE, ptr::null(), current.as_mut_ptr()) };
    if code != 0 {
        return Err(EngineError::Start {
            stage: Stage::LibreInit,
            code: io::Error::last_os_error().raw_os_error().unwrap_or(-1),
        });
    }
    Ok(unsafe { current.assume_init() })
}

#[cfg(test)]
pub(crate) mod inject {
    use std::sync::atomic::{AtomicU8, Ordering};

    use super::Callback;

    static ARMED: AtomicU8 = AtomicU8::new(0);

    pub(crate) fn arm(callback: Callback) {
        ARMED.store(callback as u8, Ordering::SeqCst);
    }

    pub(crate) fn disarm() {
        ARMED.store(0, Ordering::SeqCst);
    }

    pub(super) fn trip(callback: Callback) {
        if ARMED
            .compare_exchange(callback as u8, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            panic!("injected panic in the {callback:?} callback");
        }
    }
}

#[cfg(not(test))]
mod inject {
    use super::Callback;

    pub(super) fn trip(_callback: Callback) {}
}
