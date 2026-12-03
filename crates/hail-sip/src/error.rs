use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    #[error("invalid engine configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),
    #[error("limit exceeded: {0}")]
    LimitExceeded(Limit),
    #[error("the engine or the call is busy with an earlier request; retry later")]
    Busy,
    #[error("the engine is stopped")]
    Stopped,
    #[error("another SIP engine is running in this process")]
    AlreadyRunning,
    #[error("an engine probe is still running in this process")]
    ProbeRunning,
    #[error("SRTP keys would be sent over a TLS connection whose server is not verified")]
    InsecureTlsWithSrtp,
    #[error("the engine did not start in time")]
    StartTimeout,
    #[error("not supported on this platform: {0}")]
    Unsupported(&'static str),
    #[error("unknown account")]
    UnknownAccount,
    #[error("unknown call")]
    UnknownCall,
    #[error("unknown transfer request")]
    UnknownTransfer,
    #[error("the transfer target cannot be referred safely")]
    InvalidTarget,
    #[error("the call is not in a state that allows this operation")]
    InvalidState,
    #[error("engine start failed at {stage} (error {code})")]
    Start { stage: Stage, code: i32 },
    #[error("{operation} failed (error {code})")]
    Sip { operation: Operation, code: i32 },
    #[error("TLS trust store: {0}")]
    TlsTrust(&'static str),
    #[error("internal engine error")]
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Limit {
    Accounts,
    Calls,
    UriLength,
    FieldLength,
    DtmfDigits,
    DtmfQueue,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Limit::Accounts => "too many accounts",
            Limit::Calls => "too many calls",
            Limit::UriLength => "URI too long",
            Limit::FieldLength => "field too long",
            Limit::DtmfDigits => "too many DTMF digits",
            Limit::DtmfQueue => "too many DTMF digits waiting to be sent",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    Thread,
    LibreInit,
    Config,
    BaresipInit,
    UserAgents,
    Modules,
    EventHandler,
    MessageQueue,
    InstanceId,
    RequestListener,
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::Thread => "engine thread",
            Stage::LibreInit => "libre initialisation",
            Stage::Config => "baresip configuration",
            Stage::BaresipInit => "baresip initialisation",
            Stage::UserAgents => "user agent initialisation",
            Stage::Modules => "module initialisation",
            Stage::EventHandler => "event handler registration",
            Stage::MessageQueue => "command queue",
            Stage::InstanceId => "instance identifier",
            Stage::RequestListener => "listener for unhandled requests",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Operation {
    CreateAccount,
    SetCredentials,
    Register,
    Connect,
    Answer,
    Hold,
    Resume,
    Dtmf,
    Transfer,
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Operation::CreateAccount => "account creation",
            Operation::SetCredentials => "setting account credentials",
            Operation::Register => "registration",
            Operation::Connect => "call setup",
            Operation::Answer => "answering the call",
            Operation::Hold => "putting the call on hold",
            Operation::Resume => "resuming the call",
            Operation::Dtmf => "sending DTMF",
            Operation::Transfer => "transferring the call",
        })
    }
}

pub(crate) fn check(code: i32, operation: Operation) -> Result<(), EngineError> {
    if code == 0 {
        Ok(())
    } else {
        Err(EngineError::Sip { operation, code })
    }
}

pub(crate) fn check_start(code: i32, stage: Stage) -> Result<(), EngineError> {
    if code == 0 {
        Ok(())
    } else {
        Err(EngineError::Start { stage, code })
    }
}
