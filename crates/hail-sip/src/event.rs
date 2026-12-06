use std::time::SystemTime;

use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::audio::AudioRole;
use crate::engine::{AccountId, CallId, TransferId};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineEvent {
    Registration {
        account: AccountId,
        state: RegistrationState,
    },
    #[non_exhaustive]
    IncomingCall {
        call: CallId,
        account: AccountId,
        peer: String,
        display_name: Option<String>,
    },
    CallState {
        call: CallId,
        state: CallState,
    },
    #[non_exhaustive]
    DtmfReceived {
        call: CallId,
        digit: char,
    },
    #[non_exhaustive]
    TransferProgress {
        call: CallId,
        state: TransferState,
    },
    #[non_exhaustive]
    TransferRequested {
        call: CallId,
        target: String,
        id: TransferId,
    },
    #[non_exhaustive]
    TransferRequestWithdrawn {
        call: CallId,
        id: TransferId,
    },
    #[non_exhaustive]
    MuteChanged {
        call: CallId,
        muted: bool,
    },
    #[non_exhaustive]
    AudioDeviceFailed {
        call: CallId,
        role: AudioRole,
        using_default: bool,
    },
    EventsSkipped {
        count: u64,
    },
    EngineStopped {
        reason: StopReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistrationState {
    Registering,
    Registered,
    Unregistered,
    #[non_exhaustive]
    Failed {
        reason: RegistrationFailure,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistrationFailure {
    AuthRejected,
    TlsVerification,
    Timeout,
    Network,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallState {
    Calling,
    Ringing,
    EarlyMedia,
    Established,
    #[non_exhaustive]
    Held {
        local: bool,
        remote: bool,
    },
    #[non_exhaustive]
    Terminated {
        reason: TerminationReason,
        sip_status: Option<u16>,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TerminationReason {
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
pub enum TransferState {
    Trying,
    Ringing,
    Succeeded,
    #[non_exhaustive]
    Failed {
        status: Option<u16>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StopReason {
    Requested,
    Dropped,
    Fault,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Snapshot {
    pub accounts: Vec<AccountSummary>,
    pub calls: Vec<CallSummary>,
    pub transfer_requests: Vec<TransferRequestSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AccountSummary {
    pub account: AccountId,
    pub aor: String,
    pub registration: Option<RegistrationState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CallSummary {
    pub call: CallId,
    pub account: AccountId,
    pub direction: CallDirection,
    pub phase: CallPhase,
    pub peer: String,
    pub started: SystemTime,
    pub local_hold: bool,
    pub remote_hold: bool,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TransferRequestSummary {
    pub id: TransferId,
    pub call: CallId,
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallPhase {
    Incoming,
    Calling,
    Ringing,
    EarlyMedia,
    Established,
}

#[derive(Debug)]
pub struct EventStream {
    receiver: broadcast::Receiver<EngineEvent>,
}

impl EventStream {
    pub(crate) fn new(receiver: broadcast::Receiver<EngineEvent>) -> EventStream {
        EventStream { receiver }
    }

    pub async fn recv(&mut self) -> Option<EngineEvent> {
        match self.receiver.recv().await {
            Ok(event) => Some(event),
            Err(RecvError::Lagged(count)) => Some(EngineEvent::EventsSkipped { count }),
            Err(RecvError::Closed) => None,
        }
    }
}
