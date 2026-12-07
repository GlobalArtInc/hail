use std::future::Future;
use std::pin::Pin;

use hail_core::call_model::{EngineCall, TransferRef};
use hail_sip::EngineError;

use super::EngineAccount;

pub type CallFuture =
    Pin<Box<dyn Future<Output = Result<Option<EngineCall>, EngineError>> + Send + 'static>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallOp {
    Dial {
        account: EngineAccount,
        target: String,
    },
    AcceptTransfer(TransferRef),
    Answer(EngineCall),
    Reject {
        call: EngineCall,
        status: u16,
    },
    Hangup(EngineCall),
    Hold(EngineCall),
    Resume(EngineCall),
    Dtmf {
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
    Mute {
        call: EngineCall,
        muted: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewPhase {
    Incoming,
    Calling,
    Ringing,
    EarlyMedia,
    Established,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallView {
    pub call: EngineCall,
    pub account: EngineAccount,
    pub phase: ViewPhase,
    pub peer: String,
    pub local_hold: bool,
    pub remote_hold: bool,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferView {
    pub id: TransferRef,
    pub call: EngineCall,
    pub target: String,
}

pub fn refused(error: EngineError) -> CallFuture {
    Box::pin(std::future::ready(Err(error)))
}
