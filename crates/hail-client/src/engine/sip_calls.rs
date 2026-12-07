use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hail_core::call_model::{
    AccountRef, EndReason, EngineCall, EngineCallState, EngineInput, TransferProgress, TransferRef,
};
use hail_sip::{
    AccountId, CallId, CallPhase, CallState, EngineError, EngineEvent, Reply, SipEngine, Snapshot,
    TerminationReason, TransferId, TransferState,
};

use super::{CallFuture, CallOp, CallView, EngineAccount, EngineSignal, TransferView, ViewPhase};
use crate::engine::refused;

const RETAINED: usize = 64;
const ENGINE_REASON: &str = "engine";

struct Handles<K> {
    next: u64,
    by_engine: BTreeMap<K, u64>,
    by_handle: BTreeMap<u64, K>,
    retired: VecDeque<u64>,
}

impl<K: Ord + Copy> Default for Handles<K> {
    fn default() -> Handles<K> {
        Handles {
            next: 0,
            by_engine: BTreeMap::new(),
            by_handle: BTreeMap::new(),
            retired: VecDeque::new(),
        }
    }
}

impl<K: Ord + Copy> Handles<K> {
    fn handle(&mut self, key: K) -> u64 {
        if let Some(handle) = self.by_engine.get(&key) {
            return *handle;
        }
        self.next += 1;
        self.by_engine.insert(key, self.next);
        self.by_handle.insert(self.next, key);
        self.next
    }

    fn key(&self, handle: u64) -> Option<K> {
        self.by_handle.get(&handle).copied()
    }

    fn retire(&mut self, handle: u64) {
        if self.retired.contains(&handle) || !self.by_handle.contains_key(&handle) {
            return;
        }
        self.retired.push_back(handle);
        while self.retired.len() > RETAINED {
            if let Some(old) = self.retired.pop_front()
                && let Some(key) = self.by_handle.remove(&old)
            {
                self.by_engine.remove(&key);
            }
        }
    }
}

#[derive(Default)]
struct Tables {
    calls: Handles<CallId>,
    transfers: Handles<TransferId>,
}

#[derive(Default)]
pub(super) struct CallIds {
    tables: Mutex<Tables>,
}

impl CallIds {
    fn lock(&self) -> MutexGuard<'_, Tables> {
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn call(&self, call: CallId) -> EngineCall {
        EngineCall::new(self.lock().calls.handle(call))
    }

    fn transfer(&self, id: TransferId) -> TransferRef {
        TransferRef::new(self.lock().transfers.handle(id))
    }

    fn engine_call(&self, call: EngineCall) -> Result<CallId, EngineError> {
        self.lock()
            .calls
            .key(call.get())
            .ok_or(EngineError::UnknownCall)
    }

    fn engine_transfer(&self, id: TransferRef) -> Result<TransferId, EngineError> {
        let mut tables = self.lock();
        let key = tables
            .transfers
            .key(id.get())
            .ok_or(EngineError::UnknownTransfer)?;
        tables.transfers.retire(id.get());
        Ok(key)
    }

    fn end_call(&self, call: EngineCall) {
        self.lock().calls.retire(call.get());
    }

    fn end_transfer(&self, id: TransferRef) {
        self.lock().transfers.retire(id.get());
    }
}

fn end_reason(reason: TerminationReason) -> EndReason {
    match reason {
        TerminationReason::LocalHangup => EndReason::LocalHangup,
        TerminationReason::LocalReject => EndReason::LocalReject,
        TerminationReason::RemoteHangup => EndReason::RemoteHangup,
        TerminationReason::Rejected { status } => EndReason::Rejected { status },
        TerminationReason::Busy => EndReason::Busy,
        TerminationReason::NoAnswer => EndReason::NoAnswer,
        TerminationReason::Failed => EndReason::Failed,
        TerminationReason::Network => EndReason::Network,
        TerminationReason::AccountRemoved => EndReason::AccountRemoved,
        TerminationReason::EngineShutdown => EndReason::EngineShutdown,
        TerminationReason::Transferred => EndReason::Transferred,
        _ => EndReason::Other(ENGINE_REASON.to_owned()),
    }
}

fn call_state(state: CallState) -> Option<EngineCallState> {
    Some(match state {
        CallState::Calling => EngineCallState::Calling,
        CallState::Ringing => EngineCallState::Ringing,
        CallState::EarlyMedia => EngineCallState::EarlyMedia,
        CallState::Established => EngineCallState::Established,
        CallState::Held { local, remote, .. } => EngineCallState::Held { local, remote },
        CallState::Terminated {
            reason, sip_status, ..
        } => EngineCallState::Terminated {
            reason: end_reason(reason),
            sip_status,
        },
        _ => return None,
    })
}

fn progress(state: TransferState) -> Option<TransferProgress> {
    Some(match state {
        TransferState::Trying => TransferProgress::Trying,
        TransferState::Ringing => TransferProgress::Ringing,
        TransferState::Succeeded => TransferProgress::Succeeded,
        TransferState::Failed { status, .. } => TransferProgress::Failed { status },
        _ => return None,
    })
}

pub(super) fn signal(
    event: EngineEvent,
    ids: &CallIds,
    account: impl Fn(AccountId) -> EngineAccount,
) -> Option<EngineSignal> {
    let input = match event {
        EngineEvent::IncomingCall {
            call,
            account: line,
            peer,
            display_name,
            ..
        } => EngineInput::IncomingCall {
            call: ids.call(call),
            account: AccountRef::new(account(line).0),
            peer,
            display_name,
        },
        EngineEvent::CallState { call, state } => {
            let handle = ids.call(call);
            let state = call_state(state)?;
            if matches!(state, EngineCallState::Terminated { .. }) {
                ids.end_call(handle);
            }
            EngineInput::CallState {
                call: handle,
                state,
            }
        }
        EngineEvent::TransferProgress { call, state, .. } => EngineInput::TransferProgress {
            call: ids.call(call),
            state: progress(state)?,
        },
        EngineEvent::TransferRequested {
            call, target, id, ..
        } => EngineInput::TransferRequested {
            call: ids.call(call),
            target,
            id: ids.transfer(id),
        },
        EngineEvent::TransferRequestWithdrawn { call, id, .. } => {
            let id = ids.transfer(id);
            ids.end_transfer(id);
            EngineInput::TransferRequestWithdrawn {
                call: ids.call(call),
                id,
            }
        }
        EngineEvent::MuteChanged { call, muted, .. } => {
            return Some(EngineSignal::Muted {
                call: ids.call(call),
                muted,
            });
        }
        _ => return None,
    };
    Some(EngineSignal::Call(input))
}

fn phase(phase: CallPhase) -> ViewPhase {
    match phase {
        CallPhase::Incoming => ViewPhase::Incoming,
        CallPhase::Calling => ViewPhase::Calling,
        CallPhase::Ringing => ViewPhase::Ringing,
        CallPhase::EarlyMedia => ViewPhase::EarlyMedia,
        CallPhase::Established => ViewPhase::Established,
        _ => ViewPhase::Other,
    }
}

pub(super) fn view(
    snapshot: &Snapshot,
    ids: &CallIds,
    account: impl Fn(AccountId) -> EngineAccount,
) -> (Vec<CallView>, Vec<TransferView>) {
    let calls = snapshot
        .calls
        .iter()
        .map(|summary| CallView {
            call: ids.call(summary.call),
            account: account(summary.account),
            phase: phase(summary.phase),
            peer: summary.peer.clone(),
            local_hold: summary.local_hold,
            remote_hold: summary.remote_hold,
            muted: summary.muted,
        })
        .collect();
    let transfers = snapshot
        .transfer_requests
        .iter()
        .map(|request| TransferView {
            id: ids.transfer(request.id),
            call: ids.call(request.call),
            target: request.target.clone(),
        })
        .collect();
    (calls, transfers)
}

fn finished(submitted: Result<Reply<()>, EngineError>) -> CallFuture {
    match submitted {
        Ok(reply) => Box::pin(async move { reply.await.map(|()| None) }),
        Err(error) => refused(error),
    }
}

fn created(submitted: Result<Reply<CallId>, EngineError>, ids: &Arc<CallIds>) -> CallFuture {
    match submitted {
        Ok(reply) => {
            let ids = Arc::clone(ids);
            Box::pin(async move { Ok(Some(ids.call(reply.await?))) })
        }
        Err(error) => refused(error),
    }
}

fn on_call(
    ids: &CallIds,
    call: EngineCall,
    submit: impl FnOnce(CallId) -> Result<Reply<()>, EngineError>,
) -> CallFuture {
    match ids.engine_call(call) {
        Ok(call) => finished(submit(call)),
        Err(error) => refused(error),
    }
}

pub(super) fn submit(
    engine: &SipEngine,
    ids: &Arc<CallIds>,
    op: CallOp,
    account: Result<AccountId, EngineError>,
) -> CallFuture {
    match op {
        CallOp::Dial { target, .. } => match account {
            Ok(account) => created(engine.call(account, &target), ids),
            Err(error) => refused(error),
        },
        CallOp::AcceptTransfer(id) => match ids.engine_transfer(id) {
            Ok(id) => created(engine.accept_transfer(id), ids),
            Err(error) => refused(error),
        },
        CallOp::Answer(call) => on_call(ids, call, |call| engine.answer(call)),
        CallOp::Reject { call, status } => on_call(ids, call, |call| engine.reject(call, status)),
        CallOp::Hangup(call) => on_call(ids, call, |call| engine.hangup(call)),
        CallOp::Hold(call) => on_call(ids, call, |call| engine.hold(call)),
        CallOp::Resume(call) => on_call(ids, call, |call| engine.resume(call)),
        CallOp::Dtmf { call, digits } => on_call(ids, call, |call| {
            engine.send_dtmf(call, &digits, None::<hail_sip::DtmfMode>)
        }),
        CallOp::TransferBlind { call, target } => {
            on_call(ids, call, |call| engine.transfer_blind(call, &target))
        }
        CallOp::TransferAttended { call, other } => match ids.engine_call(other) {
            Ok(other) => on_call(ids, call, |call| engine.transfer_attended(call, other)),
            Err(error) => refused(error),
        },
        CallOp::RejectTransfer { id, status } => match ids.engine_transfer(id) {
            Ok(id) => finished(engine.reject_transfer(id, status)),
            Err(error) => refused(error),
        },
        CallOp::Mute { call, muted } => on_call(ids, call, |call| engine.set_mute(call, muted)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ended_handle_is_kept_for_late_replies_then_forgotten() {
        let mut handles: Handles<u32> = Handles::default();
        let first = handles.handle(7);
        assert_eq!(handles.handle(7), first);
        handles.retire(first);
        assert_eq!(handles.key(first), Some(7));
        assert_eq!(handles.handle(7), first);
        for key in 100..100 + u32::try_from(RETAINED).unwrap() {
            let handle = handles.handle(key);
            handles.retire(handle);
        }
        assert_eq!(handles.key(first), None);
        assert_ne!(handles.handle(7), first);
        assert!(handles.by_engine.len() <= RETAINED + 1);
    }

    #[test]
    fn a_live_handle_is_never_forgotten() {
        let mut handles: Handles<u32> = Handles::default();
        let live = handles.handle(1);
        for key in 2..2 + 2 * u32::try_from(RETAINED).unwrap() {
            let handle = handles.handle(key);
            handles.retire(handle);
        }
        assert_eq!(handles.key(live), Some(1));
    }
}
