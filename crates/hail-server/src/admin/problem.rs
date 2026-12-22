use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::problem::{ABOUT_BLANK, FieldError, FieldErrorCode, PROBLEM_JSON};
use serde::Serialize;
use uuid::Uuid;

use crate::store::StoreError;
use crate::tokens::TokenError;

const RETRY_AFTER_SECONDS: u64 = 5;
const AVATAR_RETRY_AFTER_SECONDS: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId(Uuid);

impl RequestId {
    pub fn new() -> RequestId {
        RequestId(Uuid::now_v7())
    }
}

impl Default for RequestId {
    fn default() -> RequestId {
        RequestId::new()
    }
}

impl std::fmt::Display for RequestId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<S> FromRequestParts<S> for RequestId
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<RequestId, Response> {
        Ok(parts
            .extensions
            .get::<RequestId>()
            .copied()
            .unwrap_or_default())
    }
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(rename = "type")]
    problem_type: &'static str,
    title: &'static str,
    status: u16,
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'static str>,
    request_id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    errors: Vec<FieldError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in_url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

#[derive(Debug)]
pub struct Problem<'a> {
    status: StatusCode,
    code: &'static str,
    title: &'static str,
    detail: Option<&'static str>,
    errors: Vec<FieldError>,
    sign_in_url: Option<&'a str>,
    retry_after: Option<u64>,
}

impl<'a> Problem<'a> {
    fn new(status: StatusCode, code: &'static str, title: &'static str) -> Problem<'a> {
        Problem {
            status,
            code,
            title,
            detail: None,
            errors: Vec::new(),
            sign_in_url: None,
            retry_after: None,
        }
    }

    pub fn with_detail(self, detail: &'static str) -> Problem<'a> {
        Problem {
            detail: Some(detail),
            ..self
        }
    }

    #[cfg(test)]
    pub fn field_errors(&self) -> &[FieldError] {
        &self.errors
    }

    pub fn bad_request(detail: &'static str) -> Problem<'a> {
        Problem::new(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "The request is malformed",
        )
        .with_detail(detail)
    }

    pub fn validation(errors: Vec<FieldError>) -> Problem<'a> {
        Problem {
            errors,
            ..Problem::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation_failed",
                "The request failed validation",
            )
        }
    }

    pub fn invalid_field(field: impl Into<String>, code: FieldErrorCode) -> Problem<'a> {
        Problem::validation(vec![FieldError::new(field, code)])
    }

    pub fn conflict(errors: Vec<FieldError>) -> Problem<'a> {
        Problem {
            errors,
            ..Problem::new(
                StatusCode::CONFLICT,
                "conflict",
                "The request conflicts with the current state",
            )
        }
    }

    pub fn coded_conflict(code: &'static str, title: &'static str) -> Problem<'a> {
        Problem::new(StatusCode::CONFLICT, code, title)
    }

    pub fn taken(code: &'static str, field: &str, title: &'static str) -> Problem<'a> {
        Problem {
            errors: vec![FieldError::new(field, FieldErrorCode::Taken)],
            ..Problem::coded_conflict(code, title)
        }
    }

    pub fn precondition_required() -> Problem<'a> {
        Problem::new(
            StatusCode::PRECONDITION_REQUIRED,
            "precondition_required",
            "The request must carry If-Match with the current ETag",
        )
    }

    pub fn precondition_failed() -> Problem<'a> {
        Problem::new(
            StatusCode::PRECONDITION_FAILED,
            "precondition_failed",
            "The resource changed since it was read; nothing was changed",
        )
    }

    pub fn last_auth_method() -> Problem<'a> {
        Problem::new(
            StatusCode::CONFLICT,
            "last_auth_method",
            "The last enabled sign-in method cannot be disabled",
        )
    }

    pub fn console_sign_in_method() -> Problem<'a> {
        Problem::new(
            StatusCode::CONFLICT,
            "console_sign_in_method",
            "The console signs in through this method, so it cannot be disabled",
        )
    }

    pub fn unauthenticated(sign_in_url: Option<&'a str>) -> Problem<'a> {
        Problem {
            sign_in_url,
            ..Problem::new(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "A console session is required",
            )
        }
    }

    pub fn forbidden() -> Problem<'a> {
        Problem::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "The administrator role is required",
        )
    }

    pub fn csrf_invalid() -> Problem<'a> {
        Problem::new(
            StatusCode::FORBIDDEN,
            "csrf_invalid",
            "The request failed the cross-site request check",
        )
    }

    pub fn not_found() -> Problem<'a> {
        Problem::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "The resource does not exist",
        )
    }

    pub fn avatar_not_found() -> Problem<'a> {
        Problem::new(
            StatusCode::NOT_FOUND,
            "avatar_not_found",
            "The user has no picture",
        )
    }

    pub fn avatar_too_large() -> Problem<'a> {
        Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "avatar_too_large",
            "The picture is larger than 2 MiB",
        )
    }

    pub fn avatar_unsupported_format() -> Problem<'a> {
        Problem::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "avatar_unsupported_format",
            "The picture must be a PNG, JPEG or WebP file sent with its own content type",
        )
    }

    pub fn avatar_dimensions() -> Problem<'a> {
        Problem::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "avatar_dimensions",
            "Each side of the picture must be 16 to 4096 pixels, and it must have at most 16 megapixels",
        )
    }

    pub fn avatar_invalid() -> Problem<'a> {
        Problem::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "avatar_invalid",
            "The picture cannot be decoded",
        )
    }

    pub fn avatar_busy() -> Problem<'a> {
        Problem {
            retry_after: Some(AVATAR_RETRY_AFTER_SECONDS),
            ..Problem::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "avatar_busy",
                "The server is busy processing pictures; nothing was changed",
            )
        }
    }

    pub fn sign_in_failed() -> Problem<'a> {
        Problem::new(
            StatusCode::BAD_REQUEST,
            "sign_in_failed",
            "The console sign-in could not be completed; start again",
        )
    }

    pub fn rate_limited(retry_after_seconds: u64) -> Problem<'a> {
        Problem {
            retry_after: Some(retry_after_seconds),
            ..Problem::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Too many requests; try again later",
            )
        }
    }

    pub fn store(error: &StoreError) -> Problem<'a> {
        if matches!(error, StoreError::Unavailable(_)) {
            Problem::unavailable()
        } else {
            Problem::internal()
        }
    }

    pub fn token(error: &TokenError) -> Problem<'a> {
        if error.is_unavailable() {
            Problem::unavailable()
        } else {
            Problem::internal()
        }
    }

    pub fn unavailable() -> Problem<'a> {
        Problem {
            retry_after: Some(RETRY_AFTER_SECONDS),
            ..Problem::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                "The server is temporarily unavailable; nothing was changed",
            )
        }
    }

    pub fn internal() -> Problem<'a> {
        Problem::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "The server failed to process the request; nothing was changed",
        )
    }

    pub fn respond(self, request_id: RequestId) -> Response {
        let body = Body {
            problem_type: ABOUT_BLANK,
            title: self.title,
            status: self.status.as_u16(),
            code: self.code,
            detail: self.detail,
            request_id: request_id.to_string(),
            errors: self.errors,
            sign_in_url: self.sign_in_url,
            retry_after_seconds: self.retry_after,
        };
        let mut response = match serde_json::to_vec(&body) {
            Ok(bytes) => (
                self.status,
                [(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON))],
                bytes,
            )
                .into_response(),
            Err(error) => {
                tracing::error!(%error, %request_id, "cannot encode an admin problem response");
                self.status.into_response()
            }
        };
        if let Some(seconds) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}
