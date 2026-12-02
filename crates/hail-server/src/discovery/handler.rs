use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use super::DiscoveryState;

pub const DISCOVERY_PATH: &str = "/.well-known/hail";
pub const CACHE_CONTROL: &str = "public, max-age=300";
const JSON: &str = "application/json";
const NO_STORE: &str = "no-store";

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
    let rendered = match state.cache().get(&state).await {
        Ok(rendered) => rendered,
        Err(status) => return failure(status),
    };
    let cache_control = HeaderValue::from_static(CACHE_CONTROL);
    let etag = rendered.etag.clone();
    if none_match(&headers, &rendered.etag_text) {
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
        rendered.body.clone(),
    )
        .into_response()
}
