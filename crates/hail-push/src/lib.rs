mod apns;
mod error;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod handle;
mod token;

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use uuid::Uuid;

pub use apns::{
    ApnsConfig, ApnsSender, Endpoints, PRODUCTION_URL, SANDBOX_URL, SetupError, is_topic,
};
pub use error::{PushError, Reason};
pub use handle::{ApnsHandle, Environment, InvalidHandle};
pub use token::{KeyError, ProviderKey, SigningFailed, TOKEN_REUSE_SECS, is_apple_id};

pub const DEFAULT_CALL_TTL: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallWake {
    pub account_id: Uuid,
    pub wake_id: Uuid,
    pub ttl: Duration,
}

impl CallWake {
    pub fn new(account_id: Uuid) -> CallWake {
        CallWake {
            account_id,
            wake_id: Uuid::new_v4(),
            ttl: DEFAULT_CALL_TTL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    Call(CallWake),
    Update { ttl: Duration },
}

impl Push {
    pub fn kind(&self) -> &'static str {
        match self {
            Push::Call(_) => "call",
            Push::Update { .. } => "update",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivered {
    pub apns_id: Option<Uuid>,
}

pub type PushFuture<'a> = Pin<Box<dyn Future<Output = Result<Delivered, PushError>> + Send + 'a>>;

pub trait PushSender: Send + Sync {
    fn send<'a>(&'a self, handle: &'a ApnsHandle, push: &'a Push) -> PushFuture<'a>;
}
