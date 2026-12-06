use crate::call_model::action::{Action, EngineCommand, Notice};
use crate::call_model::ids::{CallId, EngineCall};
use crate::call_model::input::{CommandKind, EndReason, Reply, TransferProgress};
use crate::call_model::model::{CallModel, Direction, Media, Phase, Transfer, TransferStage};
use crate::call_model::support::{engine, notify};

fn rank(stage: TransferStage) -> u8 {
    match stage {
        TransferStage::Requested => 0,
        TransferStage::Trying => 1,
        TransferStage::Ringing => 2,
        TransferStage::Succeeded => 3,
    }
}

fn advanced(stage: TransferStage, progress: TransferProgress) -> Option<TransferStage> {
    let next = match progress {
        TransferProgress::Trying => TransferStage::Trying,
        TransferProgress::Ringing => TransferStage::Ringing,
        TransferProgress::Succeeded => TransferStage::Succeeded,
        TransferProgress::Failed { .. } => return None,
    };
    (rank(next) > rank(stage)).then_some(next)
}

impl CallModel {
    pub(crate) fn transfer_progress(
        &mut self,
        handle: EngineCall,
        progress: TransferProgress,
        actions: &mut Vec<Action>,
    ) {
        let Some(id) = self.find_engine(handle) else {
            return;
        };
        let Some(call) = self.calls.get(&id) else {
            return;
        };
        match call.transfer {
            Transfer::Blind { stage } => self.blind_progress(id, stage, progress, actions),
            Transfer::Attended { consult, stage } => {
                self.attended_progress(id, consult, stage, progress, actions)
            }
            Transfer::None | Transfer::Consulting { .. } => {}
        }
    }

    fn blind_progress(
        &mut self,
        id: CallId,
        stage: TransferStage,
        progress: TransferProgress,
        actions: &mut Vec<Action>,
    ) {
        if stage == TransferStage::Succeeded {
            return;
        }
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        if let TransferProgress::Failed { status } = progress {
            call.transfer = Transfer::None;
            notify(actions, Notice::TransferFailed { call: id, status });
        } else if let Some(next) = advanced(stage, progress) {
            call.transfer = Transfer::Blind { stage: next };
            if next == TransferStage::Succeeded {
                notify(actions, Notice::TransferCompleted { call: id });
            }
        }
    }

    fn attended_progress(
        &mut self,
        id: CallId,
        consult: Option<CallId>,
        stage: TransferStage,
        progress: TransferProgress,
        actions: &mut Vec<Action>,
    ) {
        if stage == TransferStage::Succeeded {
            return;
        }
        if let TransferProgress::Failed { status } = progress {
            if let Some(call) = self.calls.get_mut(&id) {
                call.transfer = match consult {
                    Some(consult) => Transfer::Consulting { consult },
                    None => Transfer::None,
                };
            }
            notify(actions, Notice::TransferFailed { call: id, status });
            if consult.is_none() {
                self.resume_after_consultation(id, actions);
            }
            return;
        }
        let Some(next) = advanced(stage, progress) else {
            return;
        };
        if let Some(call) = self.calls.get_mut(&id) {
            call.transfer = Transfer::Attended {
                consult,
                stage: next,
            };
        }
        if next == TransferStage::Succeeded {
            notify(actions, Notice::TransferCompleted { call: id });
            if let Some(consult) = consult {
                self.end_call(consult, actions);
            }
        }
    }

    pub(crate) fn reply(&mut self, reply: Reply, actions: &mut Vec<Action>) {
        match reply {
            Reply::DialStarted { call, engine } => self.dial_started(call, engine, actions),
            Reply::DialFailed { call } => self.dial_failed(call, actions),
            Reply::CommandFailed { call, kind } => self.command_failed(call, kind, actions),
        }
    }

    fn dial_started(&mut self, id: CallId, handle: EngineCall, actions: &mut Vec<Action>) {
        if self.find_engine(handle).is_some() {
            return;
        }
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        if call.direction != Direction::Outgoing || call.engine.is_some() {
            return;
        }
        call.engine = Some(handle);
        if call.hangup_when_started {
            engine(actions, EngineCommand::Hangup(handle));
        }
        if let Some(state) = self.take_orphan(handle) {
            self.call_state(handle, state, actions);
        }
    }

    fn dial_failed(&mut self, id: CallId, actions: &mut Vec<Action>) {
        let pending = self
            .calls
            .get(&id)
            .is_some_and(|call| call.direction == Direction::Outgoing && call.engine.is_none());
        if pending {
            self.remove_call(id, EndReason::Failed, None, actions);
        }
    }

    fn command_failed(&mut self, handle: EngineCall, kind: CommandKind, actions: &mut Vec<Action>) {
        let Some(id) = self.find_engine(handle) else {
            return;
        };
        let others_want_audio = self
            .calls
            .values()
            .any(|other| other.id != id && other.wants_audio());
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        match kind {
            CommandKind::Answer if call.phase == Phase::Answering => call.phase = Phase::Incoming,
            CommandKind::Reject | CommandKind::Hangup => call.ending = false,
            CommandKind::Hold if call.media == Media::HoldPending => {
                call.media = if others_want_audio {
                    Media::Held
                } else {
                    Media::Live
                }
            }
            CommandKind::Resume if call.media == Media::ResumePending => call.media = Media::Held,
            CommandKind::TransferBlind => {
                if matches!(call.transfer, Transfer::Blind { .. }) {
                    call.transfer = Transfer::None;
                }
            }
            CommandKind::TransferAttended => {
                if let Transfer::Attended { consult, .. } = call.transfer {
                    call.transfer = match consult {
                        Some(consult) => Transfer::Consulting { consult },
                        None => Transfer::None,
                    };
                }
            }
            _ => {}
        }
        notify(actions, Notice::CommandFailed { call: id, kind });
    }
}
