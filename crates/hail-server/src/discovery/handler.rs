use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use super::DiscoveryState;
use super::document::{BuildError, build_document};

pub const DISCOVERY_PATH: &str = "/.well-known/hail";
pub const CACHE_CONTROL: &str = "public, max-age=60";
const JSON: &str = "application/json";
const NO_STORE: &str = "no-store";

fn etag_for(body: &[u8]) -> String {
    let digest = Sha256::digest(body);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("\"{hex}\"")
}

fn none_match(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
        })
}

fn failure(status: StatusCode) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE))],
    )
        .into_response()
}

pub async fn discovery(State(state): State<DiscoveryState>, headers: HeaderMap) -> Response {
    let document = match build_document(&state).await {
        Ok(document) => document,
        Err(error) => {
            tracing::error!(%error, "cannot build the discovery document");
            return failure(match error {
                BuildError::Source(_) => StatusCode::SERVICE_UNAVAILABLE,
                BuildError::Endpoint(_) | BuildError::Invalid(_) => {
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            });
        }
    };
    let body = match serde_json::to_vec(&document) {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(%error, "cannot serialize the discovery document");
            return failure(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    let etag_text = etag_for(&body);
    let etag = match HeaderValue::from_str(&etag_text) {
        Ok(etag) => etag,
        Err(error) => {
            tracing::error!(%error, "cannot encode the discovery ETag");
            return failure(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    let cache_control = HeaderValue::from_static(CACHE_CONTROL);
    if none_match(&headers, &etag_text) {
        return (
            StatusCode::NOT_MODIFIED,
            [(header::ETAG, etag), (header::CACHE_CONTROL, cache_control)],
        )
            .into_response();
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(JSON)),
            (header::CACHE_CONTROL, cache_control),
            (header::ETAG, etag),
        ],
        body,
    )
        .into_response()
}
