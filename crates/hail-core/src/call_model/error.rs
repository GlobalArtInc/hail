use thiserror::Error;

use crate::call_model::ids::{CallId, TransferRef};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum CommandError {
    #[error("{0} does not exist")]
    UnknownCall(CallId),
    #[error("{0} is not in a state that allows this command")]
    WrongState(CallId),
    #[error("every line is in use")]
    NoFreeLine,
    #[error("another call is still being set up")]
    CallSettingUp,
    #[error("{0} already has a transfer in progress")]
    TransferInProgress(CallId),
    #[error("{0} has no consultation call")]
    NoConsultation(CallId),
    #[error("the consultation call of {0} is not established")]
    ConsultationNotEstablished(CallId),
    #[error("{0} does not exist")]
    UnknownTransfer(TransferRef),
    #[error("the target must not be empty")]
    EmptyTarget,
    #[error("the digits are empty, too many or not DTMF symbols")]
    InvalidDigits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ConfigError {
    #[error("the number of lines must be between 1 and {max}")]
    Lines { max: usize },
}
