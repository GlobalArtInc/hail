use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::engine::{AccountId, CallId};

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
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CallState {
    Calling,
    Ringing,
    EarlyMedia,
    Established,
    #[non_exhaustive]
    Terminated {
        reason: TerminationReason,
        sip_status: Option<u16>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TerminationReason {
    LocalHangup,
    LocalReject,
    AccountRemoved,
    EngineShutdown,
    SetupFailed,
    Closed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StopReason {
    Requested,
    Dropped,
    Fault,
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
