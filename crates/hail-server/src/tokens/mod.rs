pub mod admin;
pub mod client;
mod clock;
pub mod codes;
mod console;
pub mod jwt;
pub mod keys;
mod lifetime;
pub mod metrics;
mod opaque;
mod service;

use hail_proto::discovery::Issuer;
use time::Duration;

use crate::config::TokenConfig;

pub use clock::{Clock, ManualClock, SystemClock};
pub use codes::{CodeError, CodeParams};
pub use console::{
    CONSOLE_SESSION_CREATED, CONSOLE_SIGN_OUT, ConsoleSignIn, console_secret_hash, random_secret,
};
pub use keys::{Purge, Rotation};
pub use metrics::TokenMetrics;
pub use opaque::RandomError;
pub use service::{
    AccessError, AccessRejection, AuthorizedSession, CLEANUP_INTERVAL, Cleanup, GrantError,
    IssuedTokens, ROTATED_TOKEN_MARGIN, RevokeOutcome, TokenError, TokenService,
};

pub const SESSION_LIFETIME: Duration = Duration::days(180);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSettings {
    pub issuer: String,
    pub access_ttl: Duration,
    pub refresh_ttl: Duration,
    pub session_lifetime: Duration,
    pub signing_key_rotation: Duration,
}

fn whole(value: std::time::Duration) -> Duration {
    Duration::seconds(i64::try_from(value.as_secs()).unwrap_or(i64::MAX))
}

impl TokenSettings {
    pub fn new(issuer: &Issuer, config: &TokenConfig) -> TokenSettings {
        TokenSettings {
            issuer: issuer.as_str().to_owned(),
            ..TokenSettings::without_issuer(config)
        }
    }

    pub fn without_issuer(config: &TokenConfig) -> TokenSettings {
        TokenSettings {
            issuer: String::new(),
            access_ttl: whole(config.access_ttl),
            refresh_ttl: whole(config.refresh_ttl),
            session_lifetime: SESSION_LIFETIME,
            signing_key_rotation: whole(config.signing_key_rotation),
        }
    }
}
