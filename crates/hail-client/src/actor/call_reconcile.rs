use hail_core::call_model::{
    AccountRef, Call, Direction, EndReason, EngineCallState, EngineInput, Input, Media, Phase,
};

use super::Actor;
use crate::engine::{CallView, EngineView, ViewPhase};

const LOST_REASON: &str = "lost";

fn settled(call: &Call, seen: &CallView) -> Option<EngineCallState> {
    match seen.phase {
        ViewPhase::Established => {
            let held = match call.media() {
                Media::Live | Media::HoldPending => false,
                Media::Held | Media::ResumePending => true,
                _ => return None,
            };
            let same = call.phase() == Phase::Established
                && held == seen.local_hold
                && call.remote_hold() == seen.remote_hold;
            if same {
                return None;
            }
            Some(if seen.local_hold || seen.remote_hold {
                EngineCallState::Held {
                    local: seen.local_hold,
                    remote: seen.remote_hold,
                }
            } else {
                EngineCallState::Established
            })
        }
        ViewPhase::Calling | ViewPhase::Ringing | ViewPhase::EarlyMedia
            if call.direction() == Direction::Outgoing =>
        {
            let (state, phase) = match seen.phase {
                ViewPhase::Calling => (EngineCallState::Calling, Phase::Calling),
                ViewPhase::Ringing => (EngineCallState::Ringing, Phase::Ringing),
                _ => (EngineCallState::EarlyMedia, Phase::EarlyMedia),
            };
            (call.phase() != phase).then_some(state)
        }
        _ => None,
    }
}

impl Actor {
    pub(super) fn reconcile_calls(&mut self, view: &EngineView, mark: u64) {
        let mut inputs = Vec::new();
        for call in self.calls.model.calls() {
            let Some(engine) = call.engine_call() else {
                continue;
            };
            let Some(meta) = self.calls.meta.get(&call.id()) else {
                continue;
            };
            if meta.touched > mark {
                continue;
            }
            match view.calls.iter().find(|seen| seen.call == engine) {
                None => inputs.push(EngineInput::CallState {
                    call: engine,
                    state: EngineCallState::Terminated {
                        reason: EndReason::Other(LOST_REASON.to_owned()),
                        sip_status: None,
                    },
                }),
                Some(seen) => {
                    if let Some(state) = settled(call, seen) {
                        inputs.push(EngineInput::CallState {
                            call: engine,
                            state,
                        });
                    }
                    if let Some(request) = call.transfer_request()
                        && !view.transfers.iter().any(|known| known.id == request.id)
                    {
                        inputs.push(EngineInput::TransferRequestWithdrawn {
                            call: engine,
                            id: request.id,
                        });
                    }
                }
            }
        }
        for transfer in &view.transfers {
            let known = self.calls.model.find_engine(transfer.call).and_then(|id| {
                let call = self.calls.model.call(id)?;
                let meta = self.calls.meta.get(&id)?;
                Some(meta.touched <= mark && call.transfer_request().is_none())
            });
            if known == Some(true) {
                inputs.push(EngineInput::TransferRequested {
                    call: transfer.call,
                    target: transfer.target.clone(),
                    id: transfer.id,
                });
            }
        }
        for seen in &view.calls {
            if seen.phase == ViewPhase::Incoming
                && self.calls.model.find_engine(seen.call).is_none()
                && !self.calls.recently_ended(seen.call)
            {
                inputs.push(EngineInput::IncomingCall {
                    call: seen.call,
                    account: AccountRef::new(seen.account.0),
                    peer: seen.peer.clone(),
                    display_name: None,
                });
            }
        }
        for seen in &view.calls {
            if let Some(id) = self.calls.model.find_engine(seen.call)
                && let Some(meta) = self.calls.meta.get_mut(&id)
                && meta.touched <= mark
                && meta.mutes_in_flight == 0
            {
                meta.muted = seen.muted;
            }
        }
        for input in inputs {
            self.call_input(Input::Engine(input));
        }
    }
}
