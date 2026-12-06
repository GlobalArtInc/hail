use crate::call_model::ids::{AccountRef, CallId, EngineCall, TransferRef};
use crate::call_model::input::{CommandKind, EndReason};
use crate::call_model::model::Direction;

pub const BUSY_STATUS: u16 = 486;
pub const DECLINE_STATUS: u16 = 603;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Engine(EngineCommand),
    Notify(Notice),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineCommand {
    Dial {
        call: CallId,
        account: AccountRef,
        target: String,
    },
    AcceptTransfer {
        call: CallId,
        id: TransferRef,
    },
    Answer(EngineCall),
    Reject {
        call: EngineCall,
        status: u16,
    },
    Hangup(EngineCall),
    Hold(EngineCall),
    Resume(EngineCall),
    SendDtmf {
        call: EngineCall,
        digits: String,
    },
    TransferBlind {
        call: EngineCall,
        target: String,
    },
    TransferAttended {
        call: EngineCall,
        other: EngineCall,
    },
    RejectTransfer {
        id: TransferRef,
        status: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Notice {
    IncomingCall {
        call: CallId,
        waiting: bool,
    },
    IncomingRefused {
        call: EngineCall,
        account: AccountRef,
        peer: String,
        cause: RefusalCause,
    },
    CallEnded(CallRecord),
    TransferRequested {
        call: CallId,
        id: TransferRef,
        target: String,
    },
    TransferRequestWithdrawn {
        call: CallId,
        id: TransferRef,
    },
    TransferCompleted {
        call: CallId,
    },
    TransferFailed {
        call: CallId,
        status: Option<u16>,
    },
    CommandFailed {
        call: CallId,
        kind: CommandKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RefusalCause {
    DoNotDisturb,
    NoFreeLine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CallRecord {
    pub call: CallId,
    pub account: AccountRef,
    pub direction: Direction,
    pub peer: String,
    pub display_name: Option<String>,
    pub answered: bool,
    pub reason: EndReason,
    pub sip_status: Option<u16>,
}
