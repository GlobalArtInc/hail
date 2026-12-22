use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::http::OwnCacheControl;
use crate::profile::if_none_match_hits;
use crate::store::avatars::StoredAvatar;

pub const JPEG: &str = "image/jpeg";
pub const CURRENT: &str = "private, max-age=31536000, immutable";
pub const STALE: &str = "private, max-age=86400";
pub const MISSING: &str = "private, max-age=86400";
pub const NOSNIFF: &str = "nosniff";
pub const NOTHING_RUNS: &str = "default-src 'none'";
const VERSION_PARAMETER: &str = "v";

fn requested(query: Option<&str>) -> Option<String> {
    let mut found = None;
    for (key, value) in url::form_urlencoded::parse(query?.as_bytes()) {
        if key == VERSION_PARAMETER {
            if found.is_some() {
                return None;
            }
            found = Some(value.into_owned());
        }
    }
    found
}

fn controlled(mut response: Response, cache: &'static str) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response.extensions_mut().insert(OwnCacheControl);
    response
}

pub fn image(avatar: StoredAvatar, query: Option<&str>, request: &HeaderMap) -> Option<Response> {
    let tag = format!("\"{}\"", avatar.version);
    let etag = HeaderValue::from_str(&tag).ok()?;
    let cache = if requested(query).as_deref() == Some(avatar.version.as_str()) {
        CURRENT
    } else {
        STALE
    };
    let mut response = if if_none_match_hits(request, &tag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static(JPEG))],
            avatar.image,
        )
            .into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::ETAG, etag);
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static(NOSNIFF),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(NOTHING_RUNS),
    );
    Some(controlled(response, cache))
}

pub fn missing(response: Response) -> Response {
    controlled(response, MISSING)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored() -> StoredAvatar {
        StoredAvatar {
            version: "h0123456789abcdef".to_owned(),
            image: vec![0xFF, 0xD8, 0xFF],
        }
    }

    #[test]
    fn only_a_single_matching_version_makes_the_answer_immutable() {
        let cases = [
            (Some("v=h0123456789abcdef"), CURRENT),
            (Some("x=1&v=h0123456789abcdef"), CURRENT),
            (Some("v=h0123456789abcdee"), STALE),
            (Some("v=h0123456789abcdef&v=h0123456789abcdef"), STALE),
            (Some("V=h0123456789abcdef"), STALE),
            (None, STALE),
        ];
        for (query, expected) in cases {
            let response = image(stored(), query, &HeaderMap::new()).unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{query:?}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                expected,
                "{query:?}"
            );
            assert_eq!(response.headers()[header::ETAG], "\"h0123456789abcdef\"");
            assert!(response.extensions().get::<OwnCacheControl>().is_some());
        }
    }
}
