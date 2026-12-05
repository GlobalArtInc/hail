use std::time::Duration;

use hail_proto::auth::OAuthErrorCode;
use thiserror::Error;

use crate::auth::secrets::SecretStoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Connect,
    Timeout,
    Tls,
    Protocol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CallbackError {
    #[error("the browser sent a malformed callback request")]
    Malformed,
    #[error("the callback state does not match this sign-in")]
    StateMismatch,
    #[error("the callback names another issuer")]
    IssuerMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum AuthError {
    #[error("invalid configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("the server address is not valid")]
    InvalidAddress,
    #[error("plain HTTP is refused for this address")]
    InsecureUrl,
    #[error("the system trust store has no usable certificates")]
    NoTrustAnchors,
    #[error("the {endpoint} request failed: {kind:?}")]
    Transport {
        endpoint: &'static str,
        kind: TransportKind,
    },
    #[error("the {endpoint} endpoint answered with HTTP status {status}")]
    UnexpectedStatus { endpoint: &'static str, status: u16 },
    #[error("the {endpoint} response is too large")]
    ResponseTooLarge { endpoint: &'static str },
    #[error("the {endpoint} response is not valid")]
    InvalidResponse { endpoint: &'static str },
    #[error("the discovery request was redirected too many times")]
    TooManyRedirects,
    #[error("a discovery redirect was refused")]
    RedirectRefused,
    #[error("the discovery document is not valid: {0}")]
    InvalidDiscovery(String),
    #[error("the DNS SRV lookup failed: {0}")]
    Dns(String),
    #[error("the {endpoint} endpoint refused the request: {code}")]
    OAuth {
        endpoint: &'static str,
        code: OAuthErrorCode,
        description: Option<String>,
        retry_after: Option<Duration>,
    },
    #[error("the server issued an unsupported token")]
    UnsupportedToken,
    #[error("the server offers no sign-in method with this id")]
    UnknownMethod,
    #[error("this sign-in method uses another flow")]
    WrongFlow,
    #[error("this sign-in method needs a newer version of Hail")]
    NeedsNewerVersion,
    #[error("the input does not match field `{0}` of the current step")]
    InvalidInput(String),
    #[error("the request cannot be encoded")]
    Unencodable,
    #[error("this sign-in has finished")]
    Finished,
    #[error("the browser could not be opened: {0}")]
    Browser(String),
    #[error("the loopback listener failed")]
    Loopback,
    #[error(transparent)]
    Callback(#[from] CallbackError),
    #[error("the browser sign-in timed out")]
    BrowserTimeout,
    #[error("the server ended the session")]
    SessionEnded,
    #[error("the session is signed out")]
    SignedOut,
    #[error(transparent)]
    SecretStore(#[from] SecretStoreError),
    #[error("the system random generator failed")]
    Random,
    #[error("a background task stopped")]
    TaskFailed,
}
