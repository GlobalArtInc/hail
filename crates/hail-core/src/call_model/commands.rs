use crate::call_model::action::{Action, DECLINE_STATUS, EngineCommand};
use crate::call_model::error::CommandError;
use crate::call_model::ids::{AccountRef, CallId, TransferRef};
use crate::call_model::input::Command;
use crate::call_model::model::{Call, CallModel, Media, Phase, Transfer, TransferStage};
use crate::call_model::support::engine;

pub const MAX_DTMF_DIGITS: usize = 32;

impl CallModel {
    pub(crate) fn command(
        &mut self,
        command: Command,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        match command {
            Command::Dial { account, target } => self.dial(account, target, actions),
            Command::Answer(call) => self.answer(call, actions),
            Command::Decline(call) => self.decline(call, actions),
            Command::Hangup(call) => self.hangup(call, actions),
            Command::Hold(call) => self.hold(call, actions),
            Command::Resume(call) => self.resume(call, actions),
            Command::SendDtmf { call, digits } => self.send_dtmf(call, digits, actions),
            Command::TransferBlind { call, target } => self.transfer_blind(call, target, actions),
            Command::StartConsultation {
                call,
                account,
                target,
            } => self.start_consultation(call, account, target, actions),
            Command::CompleteTransfer(call) => self.complete_transfer(call, actions),
            Command::CancelConsultation(call) => self.cancel_consultation(call, actions),
            Command::AcceptTransferRequest(id) => self.accept_transfer_request(id, actions),
            Command::RejectTransferRequest(id) => self.reject_transfer_request(id, actions),
            Command::SetDoNotDisturb(enabled) => {
                self.dnd = enabled;
                Ok(())
            }
        }
    }

    fn get(&self, id: CallId) -> Result<&Call, CommandError> {
        self.calls.get(&id).ok_or(CommandError::UnknownCall(id))
    }

    fn operable(&self, id: CallId) -> Result<&Call, CommandError> {
        let call = self.get(id)?;
        if call.phase == Phase::Established && !call.ending {
            Ok(call)
        } else {
            Err(CommandError::WrongState(id))
        }
    }

    fn dial(
        &mut self,
        account: AccountRef,
        target: String,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        require_target(&target)?;
        self.require_room()?;
        self.hold_others(None, actions);
        let call = self
            .begin_outgoing(account, target.clone(), None)
            .ok_or(CommandError::NoFreeLine)?;
        engine(
            actions,
            EngineCommand::Dial {
                call,
                account,
                target,
            },
        );
        Ok(())
    }

    fn require_room(&self) -> Result<(), CommandError> {
        if self.any_setting_up(None) {
            return Err(CommandError::CallSettingUp);
        }
        if self.free_line().is_none() {
            return Err(CommandError::NoFreeLine);
        }
        Ok(())
    }

    fn answer(&mut self, id: CallId, actions: &mut Vec<Action>) -> Result<(), CommandError> {
        let call = self.get(id)?;
        match call.phase {
            Phase::Answering if !call.ending => return Ok(()),
            Phase::Incoming if !call.ending => {}
            _ => return Err(CommandError::WrongState(id)),
        }
        if self.any_setting_up(Some(id)) {
            return Err(CommandError::CallSettingUp);
        }
        self.hold_others(Some(id), actions);
        if let Some(call) = self.calls.get_mut(&id) {
            call.phase = Phase::Answering;
            if let Some(handle) = call.engine {
                engine(actions, EngineCommand::Answer(handle));
            }
        }
        Ok(())
    }

    fn decline(&mut self, id: CallId, actions: &mut Vec<Action>) -> Result<(), CommandError> {
        let call = self.get(id)?;
        if call.phase != Phase::Incoming {
            return Err(CommandError::WrongState(id));
        }
        self.end_call(id, actions);
        Ok(())
    }

    fn hangup(&mut self, id: CallId, actions: &mut Vec<Action>) -> Result<(), CommandError> {
        self.get(id)?;
        self.end_call(id, actions);
        Ok(())
    }

    fn hold(&mut self, id: CallId, actions: &mut Vec<Action>) -> Result<(), CommandError> {
        let call = self.operable(id)?;
        if matches!(call.media, Media::Held | Media::HoldPending) {
            return Ok(());
        }
        self.request_hold(id, actions);
        Ok(())
    }

    fn resume(&mut self, id: CallId, actions: &mut Vec<Action>) -> Result<(), CommandError> {
        let call = self.operable(id)?;
        if matches!(call.media, Media::Live | Media::ResumePending) {
            return Ok(());
        }
        self.hold_others(Some(id), actions);
        self.request_resume(id, actions);
        Ok(())
    }

    fn send_dtmf(
        &mut self,
        id: CallId,
        digits: String,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        let call = self.operable(id)?;
        if call.media != Media::Live {
            return Err(CommandError::WrongState(id));
        }
        if !valid_digits(&digits) {
            return Err(CommandError::InvalidDigits);
        }
        if let Some(handle) = call.engine {
            engine(
                actions,
                EngineCommand::SendDtmf {
                    call: handle,
                    digits,
                },
            );
        }
        Ok(())
    }

    fn transfer_blind(
        &mut self,
        id: CallId,
        target: String,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        require_target(&target)?;
        let call = self.operable(id)?;
        if call.transfer_running() {
            return Err(CommandError::TransferInProgress(id));
        }
        if call.consult_for.is_some() {
            return Err(CommandError::WrongState(id));
        }
        let handle = call.engine;
        if let Some(call) = self.calls.get_mut(&id) {
            call.transfer = Transfer::Blind {
                stage: TransferStage::Requested,
            };
        }
        if let Some(handle) = handle {
            engine(
                actions,
                EngineCommand::TransferBlind {
                    call: handle,
                    target,
                },
            );
        }
        Ok(())
    }

    fn start_consultation(
        &mut self,
        id: CallId,
        account: AccountRef,
        target: String,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        require_target(&target)?;
        let call = self.operable(id)?;
        if call.transfer_running() {
            return Err(CommandError::TransferInProgress(id));
        }
        if call.consult_for.is_some() {
            return Err(CommandError::WrongState(id));
        }
        self.require_room()?;
        self.hold_others(None, actions);
        let consult = self
            .begin_outgoing(account, target.clone(), Some(id))
            .ok_or(CommandError::NoFreeLine)?;
        if let Some(call) = self.calls.get_mut(&id) {
            call.transfer = Transfer::Consulting { consult };
        }
        engine(
            actions,
            EngineCommand::Dial {
                call: consult,
                account,
                target,
            },
        );
        Ok(())
    }

    fn consultation_of(&self, id: CallId) -> Result<CallId, CommandError> {
        match self.operable(id)?.transfer {
            Transfer::Consulting { consult } => Ok(consult),
            Transfer::None => Err(CommandError::NoConsultation(id)),
            _ => Err(CommandError::TransferInProgress(id)),
        }
    }

    fn complete_transfer(
        &mut self,
        id: CallId,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        let consult = self.consultation_of(id)?;
        let other = self
            .get(consult)
            .ok()
            .filter(|call| call.phase == Phase::Established && !call.ending)
            .and_then(|call| call.engine)
            .ok_or(CommandError::ConsultationNotEstablished(id))?;
        let handle = self.get(id)?.engine;
        if let Some(call) = self.calls.get_mut(&id) {
            call.transfer = Transfer::Attended {
                consult: Some(consult),
                stage: TransferStage::Requested,
            };
        }
        if let Some(handle) = handle {
            engine(
                actions,
                EngineCommand::TransferAttended {
                    call: handle,
                    other,
                },
            );
        }
        Ok(())
    }

    fn cancel_consultation(
        &mut self,
        id: CallId,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        let consult = self.consultation_of(id)?;
        self.end_call(consult, actions);
        Ok(())
    }

    fn accept_transfer_request(
        &mut self,
        id: TransferRef,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        let (origin, account, target) = self.request_owner(id)?;
        self.require_room()?;
        let call = self
            .begin_outgoing(account, target, None)
            .ok_or(CommandError::NoFreeLine)?;
        if let Some(origin) = self.calls.get_mut(&origin) {
            origin.request = None;
        }
        engine(actions, EngineCommand::AcceptTransfer { call, id });
        Ok(())
    }

    fn reject_transfer_request(
        &mut self,
        id: TransferRef,
        actions: &mut Vec<Action>,
    ) -> Result<(), CommandError> {
        let (origin, _, _) = self.request_owner(id)?;
        if let Some(origin) = self.calls.get_mut(&origin) {
            origin.request = None;
        }
        engine(
            actions,
            EngineCommand::RejectTransfer {
                id,
                status: DECLINE_STATUS,
            },
        );
        Ok(())
    }

    fn request_owner(&self, id: TransferRef) -> Result<(CallId, AccountRef, String), CommandError> {
        self.calls
            .values()
            .find_map(|call| {
                call.request
                    .as_ref()
                    .filter(|request| request.id == id)
                    .map(|request| (call.id, call.account, request.target.clone()))
            })
            .ok_or(CommandError::UnknownTransfer(id))
    }
}

fn require_target(target: &str) -> Result<(), CommandError> {
    if target.trim().is_empty() {
        Err(CommandError::EmptyTarget)
    } else {
        Ok(())
    }
}

fn valid_digits(digits: &str) -> bool {
    !digits.is_empty()
        && digits.len() <= MAX_DTMF_DIGITS
        && digits
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'*' | b'#' | b'A'..=b'D'))
}
