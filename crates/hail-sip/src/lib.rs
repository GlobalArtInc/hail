#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(any(target_os = "ios", all(test, target_os = "macos")))]
mod apple_trust;
mod audio;
mod config;
mod engine;
mod error;
mod event;
mod reason;
mod retry;
mod runtime;
mod secret;
mod uri;

#[cfg(test)]
mod tests;

pub use uuid::Uuid;

pub use crate::audio::{AudioDevice, AudioRole};
pub use crate::config::{
    AccountConfig, AudioConfig, Codec, DtmfMode, EngineConfig, MAX_ACCOUNTS, MAX_CALLS,
    MAX_DTMF_DIGITS, MAX_PENDING_TRANSFERS, SrtpMode, TlsPolicy, TlsTrust, Transport,
};
pub use crate::engine::{AccountId, CallId, Reply, SipEngine, TransferId};
pub use crate::error::{EngineError, Limit, Operation, Stage};
pub use crate::event::{
    AccountSummary, CallDirection, CallPhase, CallState, CallSummary, EngineEvent, EventStream,
    RegistrationFailure, RegistrationState, Snapshot, StopReason, TerminationReason,
    TransferRequestSummary, TransferState,
};
pub use crate::secret::Secret;
pub use crate::uri::MAX_URI_LEN;
