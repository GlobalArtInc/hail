use hail_client::ErrorCode;
use tokio::task::JoinError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("{code}")]
    Code { code: String },
}

impl From<ErrorCode> for CoreError {
    fn from(code: ErrorCode) -> CoreError {
        CoreError::Code {
            code: code.as_str().to_owned(),
        }
    }
}

pub(crate) fn joined(error: &JoinError) -> CoreError {
    if error.is_panic() {
        tracing::error!("a core task panicked");
        ErrorCode::Failed.into()
    } else {
        ErrorCode::Stopping.into()
    }
}
