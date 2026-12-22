use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::http::OwnCacheControl;
use crate::profile::if_none_match_hits;
use crate::store::avatars::{AvatarSource, AvatarTag, StoredAvatar};

pub const JPEG: &str = "image/jpeg";
pub const CURRENT: &str = "private, max-age=31536000, immutable";
pub const STALE: &str = "private, max-age=86400";
pub const MISSING: &str = "private, max-age=86400";
pub const MISSING_VERSION: &str = "private, max-age=60";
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

fn names_version(query: Option<&str>) -> bool {
    query.is_some_and(|query| {
        url::form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key == VERSION_PARAMETER)
    })
}

fn tag_of(version: &str) -> String {
    format!("\"{version}\"")
}

pub fn unchanged(avatar: &AvatarTag, query: Option<&str>, request: &HeaderMap) -> Option<Response> {
    let tag = tag_of(&avatar.etag);
    if !if_none_match_hits(request, &tag) {
        return None;
    }
    described(
        StatusCode::NOT_MODIFIED.into_response(),
        avatar,
        &tag,
        query,
    )
}

pub fn image(avatar: StoredAvatar, query: Option<&str>, request: &HeaderMap) -> Option<Response> {
    let described_as = avatar.tag();
    let tag = tag_of(&described_as.etag);
    let response = if if_none_match_hits(request, &tag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static(JPEG))],
            avatar.image,
        )
            .into_response()
    };
    described(response, &described_as, &tag, query)
}

fn described(
    mut response: Response,
    avatar: &AvatarTag,
    tag: &str,
    query: Option<&str>,
) -> Option<Response> {
    let etag = HeaderValue::from_str(tag).ok()?;
    let current = requested(query).as_deref() == Some(avatar.version.as_str());
    let cache = if current && avatar.source == AvatarSource::Upload {
        CURRENT
    } else {
        STALE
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

pub fn missing(response: Response, query: Option<&str>) -> Response {
    let cache = if names_version(query) {
        MISSING_VERSION
    } else {
        MISSING
    };
    controlled(response, cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored() -> StoredAvatar {
        StoredAvatar {
            version: "h0123456789abcdef".to_owned(),
            source: AvatarSource::Upload,
            etag: "h0123456789abcdef".to_owned(),
            image: vec![0xFF, 0xD8, 0xFF],
        }
    }

    fn gravatar() -> StoredAvatar {
        StoredAvatar {
            version: "g0123456789abcdef".to_owned(),
            source: AvatarSource::Gravatar,
            etag: "g0123456789abcdef.00112233445566ff".to_owned(),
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

    #[test]
    fn a_gravatar_picture_is_never_immutable_and_is_tagged_by_its_bytes() {
        for query in [
            Some("v=g0123456789abcdef"),
            Some("v=g00000000000000ff"),
            None,
        ] {
            let response = image(gravatar(), query, &HeaderMap::new()).unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{query:?}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                STALE,
                "{query:?}"
            );
            assert_eq!(
                response.headers()[header::ETAG],
                "\"g0123456789abcdef.00112233445566ff\""
            );
            assert_eq!(response.headers()[header::X_CONTENT_TYPE_OPTIONS], NOSNIFF);
            assert_eq!(
                response.headers()[header::CONTENT_SECURITY_POLICY],
                NOTHING_RUNS
            );
        }
        let mut by_version = HeaderMap::new();
        by_version.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"g0123456789abcdef\""),
        );
        assert!(unchanged(&gravatar().tag(), None, &by_version).is_none());
        let mut by_bytes = HeaderMap::new();
        by_bytes.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"g0123456789abcdef.00112233445566ff\""),
        );
        let held = unchanged(&gravatar().tag(), None, &by_bytes).unwrap();
        assert_eq!(held.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(held.headers()[header::CACHE_CONTROL], STALE);
    }

    #[test]
    fn a_missing_picture_is_cached_briefly_when_the_url_names_a_version() {
        let cases = [
            (None, MISSING),
            (Some(""), MISSING),
            (Some("x=1"), MISSING),
            (Some("V=h0123456789abcdef"), MISSING),
            (Some("v=h0123456789abcdef"), MISSING_VERSION),
            (Some("x=1&v="), MISSING_VERSION),
            (Some("v=a&v=b"), MISSING_VERSION),
        ];
        for (query, expected) in cases {
            let response = missing(StatusCode::NOT_FOUND.into_response(), query);
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{query:?}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                expected,
                "{query:?}"
            );
            assert!(response.extensions().get::<OwnCacheControl>().is_some());
        }
    }

    #[test]
    fn unchanged_answers_only_a_matching_tag_with_the_headers_of_a_full_answer() {
        let version = stored().tag();
        let query = Some("v=h0123456789abcdef");
        assert!(unchanged(&version, query, &HeaderMap::new()).is_none());
        let mut other = HeaderMap::new();
        other.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"h00000000000000ff\""),
        );
        assert!(unchanged(&version, query, &other).is_none());
        let mut held = HeaderMap::new();
        held.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"h0123456789abcdef\""),
        );
        let short = unchanged(&version, query, &held).unwrap();
        let full = image(stored(), query, &held).unwrap();
        assert_eq!(short.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(full.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(short.headers(), full.headers());
        assert!(short.extensions().get::<OwnCacheControl>().is_some());
    }
}
