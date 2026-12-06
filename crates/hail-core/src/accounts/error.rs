use std::fmt;

use thiserror::Error;

use crate::auth::SecretStoreError;
use crate::error::StoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Label,
    DisplayName,
    Username,
    AuthUser,
    Domain,
    Port,
    Password,
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Field::Label => "label",
            Field::DisplayName => "display name",
            Field::Username => "username",
            Field::AuthUser => "authentication user",
            Field::Domain => "domain",
            Field::Port => "port",
            Field::Password => "password",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ManualError {
    #[error("the {0} is not valid")]
    Invalid(Field),
    #[error("manual accounts are not allowed for this domain at the moment")]
    Forbidden,
    #[error("there is no such manual account")]
    NotFound,
    #[error("too many manual accounts")]
    TooMany,
    #[error("manual accounts have stopped")]
    Stopped,
    #[error("a random account id could not be generated")]
    NoRandomness,
    #[error("the account store failed: {0}")]
    Store(String),
    #[error(transparent)]
    Secrets(#[from] SecretStoreError),
}

impl From<StoreError> for ManualError {
    fn from(error: StoreError) -> ManualError {
        ManualError::Store(error.to_string())
    }
}
