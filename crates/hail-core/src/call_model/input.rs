use crate::call_model::ids::{AccountRef, CallId, EngineCall, TransferRef};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Command(Command),
    Engine(EngineInput),
    Reply(Reply),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command {
    Dial {
        account: AccountRef,
        target: String,
    },
    Answer(CallId),
    Decline(CallId),
    Hangup(CallId),
    Hold(CallId),
    Resume(CallId),
    SendDtmf {
        call: CallId,
        digits: String,
    },
    TransferBlind {
        call: CallId,
        target: String,
    },
    StartConsultation {
        call: CallId,
        account: AccountRef,
        target: String,
    },
    CompleteTransfer(CallId),
    CancelConsultation(CallId),
    AcceptTransferRequest(TransferRef),
    RejectTransferRequest(TransferRef),
    SetDoNotDisturb(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineInput {
    IncomingCall {
        call: EngineCall,
        account: AccountRef,
        peer: String,
        display_name: Option<String>,
    },
    CallState {
        call: EngineCall,
        state: EngineCallState,
    },
    TransferProgress {
        call: EngineCall,
        state: TransferProgress,
    },
    TransferRequested {
        call: EngineCall,
        target: String,
        id: TransferRef,
    },
    TransferRequestWithdrawn {
        call: EngineCall,
        id: TransferRef,
    },
    EngineStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineCallState {
    Calling,
    Ringing,
    EarlyMedia,
    Established,
    Held {
        local: bool,
        remote: bool,
    },
    Terminated {
        reason: EndReason,
        sip_status: Option<u16>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndReason {
    LocalHangup,
    LocalReject,
    RemoteHangup,
    Rejected { status: u16 },
    Busy,
    NoAnswer,
    Failed,
    Network,
    AccountRemoved,
    EngineShutdown,
    Transferred,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TransferProgress {
    Trying,
    Ringing,
    Succeeded,
    Failed { status: Option<u16> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandKind {
    Dial,
    Answer,
    Reject,
    Hangup,
    Hold,
    Resume,
    Dtmf,
    TransferBlind,
    TransferAttended,
    RejectTransfer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reply {
    DialStarted { call: CallId, engine: EngineCall },
    DialFailed { call: CallId },
    CommandFailed { call: EngineCall, kind: CommandKind },
}
