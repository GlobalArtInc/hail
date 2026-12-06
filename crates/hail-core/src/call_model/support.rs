use crate::call_model::action::{Action, CallRecord, EngineCommand, Notice};
use crate::call_model::ids::{AccountRef, CallId, EngineCall};
use crate::call_model::input::EndReason;
use crate::call_model::model::{Call, CallModel, Direction, Media, Phase, Transfer};

pub(crate) fn engine(actions: &mut Vec<Action>, command: EngineCommand) {
    actions.push(Action::Engine(command));
}

pub(crate) fn notify(actions: &mut Vec<Action>, notice: Notice) {
    actions.push(Action::Notify(notice));
}

impl CallModel {
    pub(crate) fn hold_others(&mut self, except: Option<CallId>, actions: &mut Vec<Action>) {
        let ids: Vec<CallId> = self
            .calls
            .values()
            .filter(|call| Some(call.id) != except && call.wants_audio())
            .map(|call| call.id)
            .collect();
        for id in ids {
            self.request_hold(id, actions);
        }
    }

    pub(crate) fn request_hold(&mut self, id: CallId, actions: &mut Vec<Action>) {
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        call.media = Media::HoldPending;
        if let Some(handle) = call.engine {
            engine(actions, EngineCommand::Hold(handle));
        }
    }

    pub(crate) fn request_resume(&mut self, id: CallId, actions: &mut Vec<Action>) {
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        call.media = Media::ResumePending;
        if let Some(handle) = call.engine {
            engine(actions, EngineCommand::Resume(handle));
        }
    }

    pub(crate) fn any_setting_up(&self, except: Option<CallId>) -> bool {
        self.calls
            .values()
            .any(|call| Some(call.id) != except && call.is_setting_up())
    }

    pub(crate) fn begin_outgoing(
        &mut self,
        account: AccountRef,
        target: String,
        consult_for: Option<CallId>,
    ) -> Option<CallId> {
        let line = self.free_line()?;
        let id = self.allocate_id();
        self.calls.insert(
            id,
            Call {
                id,
                line,
                account,
                direction: Direction::Outgoing,
                peer: target,
                display_name: None,
                phase: Phase::Calling,
                engine: None,
                media: Media::Live,
                remote_hold: false,
                ending: false,
                answered: false,
                hangup_when_started: false,
                transfer: Transfer::None,
                consult_for,
                request: None,
            },
        );
        Some(id)
    }

    pub(crate) fn end_call(&mut self, id: CallId, actions: &mut Vec<Action>) {
        let Some(call) = self.calls.get_mut(&id) else {
            return;
        };
        if call.ending {
            return;
        }
        call.ending = true;
        match (call.phase, call.engine) {
            (Phase::Incoming, Some(handle)) => engine(
                actions,
                EngineCommand::Reject {
                    call: handle,
                    status: crate::call_model::action::DECLINE_STATUS,
                },
            ),
            (_, Some(handle)) => engine(actions, EngineCommand::Hangup(handle)),
            (_, None) => call.hangup_when_started = true,
        }
    }

    pub(crate) fn resume_after_consultation(&mut self, id: CallId, actions: &mut Vec<Action>) {
        let Some(call) = self.calls.get(&id) else {
            return;
        };
        let eligible = call.phase == Phase::Established
            && !call.ending
            && matches!(call.media, Media::Held | Media::HoldPending);
        if eligible && !self.calls.values().any(Call::wants_audio) {
            self.request_resume(id, actions);
        }
    }

    pub(crate) fn remove_call(
        &mut self,
        id: CallId,
        reason: EndReason,
        sip_status: Option<u16>,
        actions: &mut Vec<Action>,
    ) {
        let Some(call) = self.calls.remove(&id) else {
            return;
        };
        notify(
            actions,
            Notice::CallEnded(CallRecord {
                call: id,
                account: call.account,
                direction: call.direction,
                peer: call.peer.clone(),
                display_name: call.display_name.clone(),
                answered: call.answered,
                reason,
                sip_status,
            }),
        );
        if let Transfer::Consulting { consult }
        | Transfer::Attended {
            consult: Some(consult),
            ..
        } = call.transfer
            && let Some(other) = self.calls.get_mut(&consult)
        {
            other.consult_for = None;
        }
        let Some(original) = call.consult_for else {
            return;
        };
        let Some(entry) = self.calls.get_mut(&original) else {
            return;
        };
        match entry.transfer {
            Transfer::Consulting { consult } if consult == id => {
                entry.transfer = Transfer::None;
                self.resume_after_consultation(original, actions);
            }
            Transfer::Attended {
                consult: Some(consult),
                stage,
            } if consult == id => {
                entry.transfer = Transfer::Attended {
                    consult: None,
                    stage,
                };
            }
            _ => {}
        }
    }

    pub(crate) fn take_orphan(
        &mut self,
        handle: EngineCall,
    ) -> Option<crate::call_model::input::EngineCallState> {
        let index = self
            .orphans
            .iter()
            .position(|(known, _)| *known == handle)?;
        Some(self.orphans.remove(index).1)
    }

    pub(crate) fn stash_orphan(
        &mut self,
        handle: EngineCall,
        state: crate::call_model::input::EngineCallState,
    ) {
        let _ = self.take_orphan(handle);
        if self.orphans.len() >= crate::call_model::model::MAX_ORPHANS {
            self.orphans.remove(0);
        }
        self.orphans.push((handle, state));
    }
}
