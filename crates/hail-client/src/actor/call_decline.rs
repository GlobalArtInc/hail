use hail_core::call_model::{Action, BUSY_STATUS, Command, DECLINE_STATUS, EngineCommand};

use super::{Actor, Reply};
use crate::error::ErrorCode;
use crate::request::CallDecline;

impl Actor {
    pub(super) fn decline(
        &mut self,
        args: &CallDecline,
        reply: Reply,
    ) -> Result<(), (Reply, ErrorCode)> {
        let busy = args.busy;
        self.on_call_then(&args.call_id, Command::Decline, reply, |actions| {
            if busy {
                reject_as_busy(actions);
            }
        })
    }
}

fn reject_as_busy(actions: &mut [Action]) {
    for action in actions {
        if let Action::Engine(EngineCommand::Reject { status, .. }) = action
            && *status == DECLINE_STATUS
        {
            *status = BUSY_STATUS;
        }
    }
}
