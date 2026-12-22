mod audio;
mod calls;
mod lines;
mod mapping;
mod registration;
mod sip;
mod sip_calls;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use hail_core::call_model::{EngineCall, EngineInput};
use hail_sip::{AccountConfig, AudioDevice, AudioRole, EngineConfig, EngineError};

pub(crate) use audio::EngineAudioSink;
pub use calls::{CallFuture, CallOp, CallView, TransferView, ViewPhase, refused};
pub(crate) use lines::{LineInfo, Lines};
pub use sip::start_sip_engine;

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, EngineError>> + Send + 'a>>;
pub type StopFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
pub type SignalFuture<'a> = Pin<Box<dyn Future<Output = Option<EngineSignal>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EngineAccount(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    Credentials,
    Forbidden,
    Limit,
    NotFound,
    Tls,
    Network,
    Server,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrationFault {
    pub kind: FaultKind,
    pub status: Option<u16>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineRegistration {
    Registering,
    Registered,
    Unregistered,
    Failed(RegistrationFault),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineSignal {
    Registration {
        account: EngineAccount,
        state: LineRegistration,
    },
    Skipped {
        count: u64,
    },
    Stopped {
        requested: bool,
    },
    Call(EngineInput),
    Muted {
        call: EngineCall,
        muted: bool,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EngineView {
    pub accounts: Vec<(EngineAccount, Option<LineRegistration>)>,
    pub calls: Vec<CallView>,
    pub transfers: Vec<TransferView>,
}

pub trait SipPort: Send + Sync + 'static {
    fn register(&self, config: AccountConfig) -> PortFuture<'_, EngineAccount>;

    fn update(&self, account: EngineAccount, config: AccountConfig) -> PortFuture<'_, ()>;

    fn unregister(&self, account: EngineAccount) -> PortFuture<'_, ()>;

    fn route_audio(&self, role: AudioRole, device: &AudioDevice) -> Result<(), EngineError>;

    fn snapshot(&self) -> PortFuture<'_, EngineView>;

    fn submit(&self, op: CallOp) -> CallFuture;

    fn network_changed(&self) -> PortFuture<'_, ()>;

    fn audio_session(&self, active: bool) -> PortFuture<'static, ()>;

    fn pause_registrations(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Unsupported("pausing registrations")) })
    }

    fn resume_registrations(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Unsupported("resuming registrations")) })
    }

    fn set_registration(&self, _: EngineAccount, _: bool) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Unsupported("switching one registration")) })
    }

    fn shutdown(&self) -> StopFuture;
}

pub trait SipEvents: Send + 'static {
    fn recv(&mut self) -> SignalFuture<'_>;
}

pub struct StartedEngine {
    pub port: Arc<dyn SipPort>,
    pub events: Box<dyn SipEvents>,
}

pub type StartEngine =
    Arc<dyn Fn(EngineConfig) -> Result<StartedEngine, EngineError> + Send + Sync>;

pub(crate) struct NoEngine;

impl SipPort for NoEngine {
    fn register(&self, _: AccountConfig) -> PortFuture<'_, EngineAccount> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn update(&self, _: EngineAccount, _: AccountConfig) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn unregister(&self, _: EngineAccount) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn route_audio(&self, _: AudioRole, _: &AudioDevice) -> Result<(), EngineError> {
        Err(EngineError::Stopped)
    }

    fn snapshot(&self) -> PortFuture<'_, EngineView> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn submit(&self, _: CallOp) -> CallFuture {
        refused(EngineError::Stopped)
    }

    fn network_changed(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn audio_session(&self, _: bool) -> PortFuture<'static, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn pause_registrations(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn resume_registrations(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn set_registration(&self, _: EngineAccount, _: bool) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn shutdown(&self) -> StopFuture {
        Box::pin(async {})
    }
}

pub(crate) struct NoSignals;

impl SipEvents for NoSignals {
    fn recv(&mut self) -> SignalFuture<'_> {
        Box::pin(async { None })
    }
}
