#![deny(unsafe_op_in_unsafe_fn)]

mod config;
mod engine;
mod error;
mod event;
mod runtime;
mod secret;
mod uri;

#[cfg(test)]
mod tests;

pub use crate::config::{
    AccountConfig, AudioConfig, Codec, EngineConfig, MAX_ACCOUNTS, MAX_CALLS, SrtpMode, TlsPolicy,
    TlsTrust, Transport,
};
pub use crate::engine::{AccountId, CallId, Reply, SipEngine};
pub use crate::error::{EngineError, Limit, Operation, Stage};
pub use crate::event::{
    CallState, EngineEvent, EventStream, RegistrationState, StopReason, TerminationReason,
};
pub use crate::secret::Secret;
pub use crate::uri::MAX_URI_LEN;
