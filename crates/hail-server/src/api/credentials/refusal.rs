use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use uuid::Uuid;

use super::metrics::Reason;
use crate::auth::{self, problem};
use crate::store::StoreError;

#[derive(Debug)]
pub(super) enum Refusal {
    Console,
    Limited {
        retry_after_secs: u64,
    },
    Request {
        status: StatusCode,
        code: &'static str,
        title: &'static str,
    },
    NotFound {
        account: Option<Uuid>,
        cause: &'static str,
    },
    Mode {
        account: Uuid,
    },
    NoCredentials {
        account: Uuid,
    },
    Unusable {
        account: Uuid,
    },
    SecretFailed,
    Unavailable,
    AuditFailed,
    Internal,
}

impl Refusal {
    pub(super) fn request(status: StatusCode, code: &'static str, title: &'static str) -> Refusal {
        Refusal::Request {
            status,
            code,
            title,
        }
    }

    pub(super) fn store(error: &StoreError) -> Refusal {
        tracing::error!(%error, "credential request failed");
        match error {
            StoreError::Unavailable(_) => Refusal::Unavailable,
            _ => Refusal::Internal,
        }
    }

    pub(super) fn reason(&self) -> Reason {
        match self {
            Refusal::Console => Reason::ConsoleSession,
            Refusal::Limited { .. } => Reason::RateLimited,
            Refusal::Request { .. } => Reason::InvalidRequest,
            Refusal::NotFound { .. } => Reason::AccountNotFound,
            Refusal::Mode { .. } => Reason::ModeUnsupported,
            Refusal::NoCredentials { .. } => Reason::NoCredentials,
            Refusal::Unusable { .. } => Reason::AccountUnusable,
            Refusal::SecretFailed => Reason::SecretFailed,
            Refusal::Unavailable => Reason::Unavailable,
            Refusal::AuditFailed => Reason::AuditFailed,
            Refusal::Internal => Reason::Internal,
        }
    }

    pub(super) fn denial(&self) -> Option<(Option<Uuid>, &'static str)> {
        match self {
            Refusal::Console => Some((None, Reason::ConsoleSession.label())),
            Refusal::NotFound { account, cause } => Some((*account, *cause)),
            Refusal::Mode { account } => Some((Some(*account), Reason::ModeUnsupported.label())),
            Refusal::NoCredentials { account } => {
                Some((Some(*account), Reason::NoCredentials.label()))
            }
            Refusal::Unusable { account } => {
                Some((Some(*account), Reason::AccountUnusable.label()))
            }
            _ => None,
        }
    }

    pub(super) fn response(&self) -> Response {
        match self {
            Refusal::Console => problem(
                StatusCode::FORBIDDEN,
                "console_forbidden",
                "Console sessions cannot receive SIP credentials",
            ),
            Refusal::Limited { retry_after_secs } => {
                let mut response = problem(
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limited",
                    "Too many credential requests, retry later",
                );
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(*retry_after_secs));
                response
            }
            Refusal::Request {
                status,
                code,
                title,
            } => problem(*status, code, title),
            Refusal::NotFound { .. } => problem(
                StatusCode::NOT_FOUND,
                "account_not_found",
                "The account was not found",
            ),
            Refusal::Mode { .. } => problem(
                StatusCode::CONFLICT,
                "credential_mode_unsupported",
                "This server cannot deliver credentials in the account's credential mode yet",
            ),
            Refusal::NoCredentials { .. } => problem(
                StatusCode::CONFLICT,
                "no_credentials",
                "The account has no stored password",
            ),
            Refusal::Unusable { .. } => problem(
                StatusCode::CONFLICT,
                "account_unusable",
                "The account settings cannot be used",
            ),
            Refusal::SecretFailed | Refusal::Internal => problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "The server failed to process the request",
            ),
            Refusal::Unavailable | Refusal::AuditFailed => auth::unavailable(),
        }
    }
}
