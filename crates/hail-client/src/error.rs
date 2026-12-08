use hail_core::CoreError;
use hail_core::accounts::ManualError;
use hail_core::auth::AuthError;
use hail_core::network::InvalidWatchSettings;
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Failed,
    Stopping,
    InvalidArgument,
    Forbidden,
    Busy,
    NotFound,
    Refused,
    NotSignedIn,
    Unavailable,
    AlreadyExists,
    Cancelled,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Stopping => "stopping",
            Self::InvalidArgument => "invalid_argument",
            Self::Forbidden => "forbidden",
            Self::Busy => "busy",
            Self::NotFound => "not_found",
            Self::Refused => "refused",
            Self::NotSignedIn => "not_signed_in",
            Self::Unavailable => "unavailable",
            Self::AlreadyExists => "already_exists",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum StartError {
    #[error("the core did not start: {0}")]
    Core(#[source] CoreError),
    #[error("the sign-in client did not start: {0}")]
    Auth(#[source] AuthError),
    #[error("manual accounts did not start: {0}")]
    Accounts(#[source] ManualError),
    #[error("a start-up task stopped before it finished")]
    Task,
    #[error("the network watch did not start: {0}")]
    Network(#[source] InvalidWatchSettings),
}

pub(crate) fn manual_error(error: ManualError) -> ErrorCode {
    match error {
        ManualError::Invalid(_) => ErrorCode::InvalidArgument,
        ManualError::Forbidden | ManualError::TooMany => ErrorCode::Refused,
        ManualError::NotFound => ErrorCode::NotFound,
        ManualError::Stopped => ErrorCode::Stopping,
        _ => ErrorCode::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [ErrorCode; 11] = [
        ErrorCode::Failed,
        ErrorCode::Stopping,
        ErrorCode::InvalidArgument,
        ErrorCode::Forbidden,
        ErrorCode::Busy,
        ErrorCode::NotFound,
        ErrorCode::Refused,
        ErrorCode::NotSignedIn,
        ErrorCode::Unavailable,
        ErrorCode::AlreadyExists,
        ErrorCode::Cancelled,
    ];

    #[test]
    fn error_codes_are_bare_snake_case_strings() {
        for code in ALL {
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                serde_json::Value::String(code.as_str().to_owned())
            );
        }
    }
}
