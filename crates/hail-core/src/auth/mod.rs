mod access;
mod address;
mod browser;
mod callback;
mod challenge;
mod client;
mod clock;
mod discovery;
#[cfg(test)]
mod discovery_srv_tests;
mod error;
pub(crate) mod http;
#[cfg(test)]
mod http_tests;
mod loopback;
mod pkce;
pub(crate) mod secrets;
mod session;
mod srv;

pub use address::ServerAddress;
pub use browser::{BrowserCallback, BrowserOpenError, BrowserOpener, BrowserSignin, SystemBrowser};
pub use callback::MAX_CALLBACK_BYTES;
pub use challenge::{ChallengeProgress, ChallengeSignin, StepPrompt};
pub use client::{AuthClient, AuthConfig, AuthDeps, CallbackPages, RedirectMode, Transport};
pub use clock::{Clock, ManualClock, SystemClock};
pub use discovery::{Availability, MethodChoice, Server, SignInFlow, WELL_KNOWN_PATH};
pub use error::{AuthError, CallbackError, TransportKind};
pub use http::is_loopback;
pub use secrets::{
    MemorySecretStore, SecretKey, SecretKind, SecretStore, SecretStoreError, StoreUnavailable,
};
pub use session::Session;
pub use srv::{SrvError, SrvFuture, SrvLookup, SrvTarget, SystemSrv};
