use crate::wire::message::Message;
use crate::wire::state::WireState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Updated,
    Stale,
    Resubscribe,
}

#[derive(Debug, Default)]
pub struct Mirror {
    last: Option<u64>,
    state: Option<WireState>,
}

impl Mirror {
    pub fn new() -> Mirror {
        Mirror::default()
    }

    pub fn state(&self) -> Option<&WireState> {
        self.state.as_ref()
    }

    pub fn last_rev(&self) -> Option<u64> {
        self.last
    }

    pub fn apply(&mut self, message: Message) -> Applied {
        let rev = message.rev();
        if self.last.is_some_and(|last| rev <= last) {
            return Applied::Stale;
        }
        match message {
            Message::Snapshot { state, .. } => {
                self.state = Some(*state);
                self.last = Some(rev);
                Applied::Updated
            }
            Message::Slice { slice, .. } => {
                let (Some(last), Some(state)) = (self.last, self.state.as_mut()) else {
                    return Applied::Resubscribe;
                };
                if rev != last + 1 {
                    return Applied::Resubscribe;
                }
                (*slice).apply(state);
                self.last = Some(rev);
                Applied::Updated
            }
            Message::Notice { .. } => {
                let (Some(last), Some(_)) = (self.last, self.state.as_ref()) else {
                    return Applied::Resubscribe;
                };
                if rev != last + 1 {
                    return Applied::Resubscribe;
                }
                self.last = Some(rev);
                Applied::Updated
            }
        }
    }
}
