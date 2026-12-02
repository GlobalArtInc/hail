use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::{Map, Value};

use super::refusal::Refusal;
use crate::api::{BodyReaders, is_json};
use crate::http::{self, BodyError};

const MAX_BODY_BYTES: usize = 1024;

pub(super) async fn empty_body(readers: &BodyReaders, request: Request) -> Result<(), Refusal> {
    let (parts, body) = request.into_parts();
    let bytes = match http::read_body(&readers.0, body, MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(BodyError::Busy) => return Err(Refusal::Unavailable),
        Err(BodyError::Timeout) => {
            return Err(Refusal::request(
                StatusCode::REQUEST_TIMEOUT,
                "body_timeout",
                "The request body was not received in time",
            ));
        }
        Err(BodyError::Unreadable) => {
            return Err(Refusal::request(
                StatusCode::PAYLOAD_TOO_LARGE,
                "body_too_large",
                "The request body is too large or unreadable",
            ));
        }
    };
    if bytes.is_empty() {
        return Ok(());
    }
    if !is_json(&parts.headers) {
        return Err(Refusal::request(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "The request body must be application/json",
        ));
    }
    match serde_json::from_slice::<Map<String, Value>>(&bytes) {
        Ok(members) if members.is_empty() => Ok(()),
        _ => Err(Refusal::request(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "The request body must be empty or an empty JSON object",
        )),
    }
}
