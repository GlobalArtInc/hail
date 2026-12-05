use crate::call_model::action::{Action, BUSY_STATUS, EngineCommand, Notice, RefusalCause};
use crate::call_model::ids::{AccountRef, CallId, EngineCall, TransferRef};
use crate::call_model::input::{EndReason, EngineCallState, EngineInput};
use crate::call_model::model::{
    Call, CallModel, Direction, Media, Phase, Transfer, TransferRequest,
};
use crate::call_model::support::{engine, notify};

impl CallModel {
    pub(crate) fn engine_input(&mut self, input: EngineInput, actions: &mut Vec<Action>) {
        match input {
            EngineInput::IncomingCall {
                call,
                account,
                peer,
                display_name,
            } => self.incoming_call(call, account, peer, display_name, actions),
            EngineInput::CallState { call, state } => self.call_state(call, state, actions),
            EngineInput::TransferRequested { call, target, id } => {
                self.transfer_requested(call, target, id, actions)
            }
            EngineInput::TransferRequestWithdrawn { call, id } => {
                self.transfer_withdrawn(call, id, actions)
            }
            EngineInput::TransferProgress { call, state } => {
                self.transfer_progress(call, state, actions)
            }
            EngineInput::EngineStopped => self.engine_stopped(actions),
        }
    }

    fn incoming_call(
        &mut self,
        handle: EngineCall,
        account: AccountRef,
        peer: String,
        display_name: Option<String>,
        actions: &mut Vec<Action>,
    ) {
        if self.find_engine(handle).is_some() {
            return;
        }
        let _ = self.take_orphan(handle);
        let cause = if self.dnd {
            Some(RefusalCause::DoNotDisturb)
        } else if self.free_line().is_none() {
            Some(RefusalCause::NoFreeLine)
        } else {
            None
        };
        if let Some(cause) = cause {
            engine(
                actions,
                EngineCommand::Reject {
                    call: handle,
                    status: BUSY_STATUS,
                },
            );
            notify(
                actions,
                Notice::IncomingRefused {
                    call: handle,
                    account,
                    peer,
                    cause,
                },
            );
            return;
        }
        let waiting = !self.calls.is_empty();
        let Some(line) = self.free_line() else {
            return;
        };
        let id = self.allocate_id();
        self.calls.insert(
            id,
            Call {
                id,
                line,
                account,
                direction: Direction::Incoming,
                peer,
                display_name,
                phase: Phase::Incoming,
                engine: Some(handle),
                media: Media::Live,
                remote_hold: false,
                ending: false,
                answered: false,
                hangup_when_started: false,
                transfer: Transfer::None,
                consult_for: None,
                request: None,
            },
        );
        notify(actions, Notice::IncomingCall { call: id, waiting });
    }

    pub(crate) fn call_state(
        &mut self,
        handle: EngineCall,
        state: EngineCallState,
        actions: &mut Vec<Action>,
    ) {
        let Some(id) = self.find_engine(handle) else {
            self.stash_orphan(handle, state);
            return;
        };
        match state {
            EngineCallState::Calling => self.dialing_stage(id, Phase::Calling),
            EngineCallState::Ringing => self.dialing_stage(id, Phase::Ringing),
            EngineCallState::EarlyMedia => self.dialing_stage(id, Phase::EarlyMedia),
            EngineCallState::Established => self.media_state(id, false, false, actions),
            EngineCallState::Held { local, remote } => self.media_state(id, local, remote, actions),
            EngineCallState::Terminated { reason, sip_status } => {
                self.remove_call(id, reason, sip_status, actions)
            }
        }
    }

    fn dialing_stage(&mut self, id: CallId, stage: Phase) {
        if let Some(call) = self.calls.get_mut(&id)
            && call.direction == Direction::Outgoing
            && call.is_setting_up()
            && call.phase != Phase::Answering
        {
            call.phase = stage;
        }
    }

    fn media_state(&mut self, id: CallId, local: bool, remote: bool, actions: &mut Vec<Action>) {
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        let was_established = call.phase == Phase::Established;
        call.phase = Phase::Established;
        call.answered = true;
        call.remote_hold = remote;
        call.media = match (call.media, local, was_established) {
            (_, true, _) => Media::Held,
            (Media::HoldPending, false, true) => Media::HoldPending,
            (_, false, _) => Media::Live,
        };
        if call.media == Media::Live {
            self.hold_others(Some(id), actions);
        }
    }

    fn transfer_requested(
        &mut self,
        handle: EngineCall,
        target: String,
        id: TransferRef,
        actions: &mut Vec<Action>,
    ) {
        let Some(call_id) = self.find_engine(handle) else {
            return;
        };
        let Some(call) = self.calls.get_mut(&call_id) else {
            return;
        };
        if call.ending || call.phase != Phase::Established {
            return;
        }
        if call.request.as_ref().is_some_and(|known| known.id == id) {
            return;
        }
        call.request = Some(TransferRequest {
            id,
            target: target.clone(),
        });
        notify(
            actions,
            Notice::TransferRequested {
                call: call_id,
                id,
                target,
            },
        );
    }

    fn transfer_withdrawn(
        &mut self,
        handle: EngineCall,
        id: TransferRef,
        actions: &mut Vec<Action>,
    ) {
        let Some(call_id) = self.find_engine(handle) else {
            return;
        };
        let Some(call) = self.calls.get_mut(&call_id) else {
            return;
        };
        if call.request.as_ref().is_some_and(|known| known.id == id) {
            call.request = None;
            notify(
                actions,
                Notice::TransferRequestWithdrawn { call: call_id, id },
            );
        }
    }

    fn engine_stopped(&mut self, actions: &mut Vec<Action>) {
        let ids: Vec<CallId> = self.calls.keys().copied().collect();
        for id in ids {
            self.remove_call(id, EndReason::EngineShutdown, None, actions);
        }
        self.orphans.clear();
    }
}
