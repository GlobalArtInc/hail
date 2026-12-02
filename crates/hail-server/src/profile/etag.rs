use axum::http::HeaderMap;
use axum::http::header::IF_NONE_MATCH;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

const WEAK_PREFIX: &str = "W/";
const ANY: &str = "*";

pub fn etag_of(body: &[u8]) -> String {
    let digest = Sha256::digest(body);
    format!("\"{}\"", URL_SAFE_NO_PAD.encode(digest))
}

pub fn if_none_match_hits(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == ANY || candidate.strip_prefix(WEAK_PREFIX).unwrap_or(candidate) == etag
        })
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(IF_NONE_MATCH, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn the_tag_is_strong_quoted_and_depends_on_every_byte() {
        let tag = etag_of(b"{}");
        assert!(tag.starts_with('"') && tag.ends_with('"') && !tag.starts_with("W/"));
        assert_eq!(tag, etag_of(b"{}"));
        assert_ne!(tag, etag_of(b"{ }"));
        assert_eq!(tag.len(), 45);
    }

    #[test]
    fn if_none_match_forms() {
        let tag = etag_of(b"body");
        let other = etag_of(b"other");
        assert!(!if_none_match_hits(&headers(&[]), &tag));
        assert!(if_none_match_hits(&headers(&[&tag]), &tag));
        assert!(if_none_match_hits(&headers(&["*"]), &tag));
        assert!(if_none_match_hits(&headers(&[&format!("W/{tag}")]), &tag));
        assert!(if_none_match_hits(
            &headers(&[&format!("{other}, {tag}")]),
            &tag
        ));
        assert!(if_none_match_hits(
            &headers(&[&format!("{other} ,W/{tag}")]),
            &tag
        ));
        assert!(if_none_match_hits(&headers(&[&other, &tag]), &tag));
        assert!(!if_none_match_hits(&headers(&[&other]), &tag));
        assert!(!if_none_match_hits(&headers(&[""]), &tag));
        assert!(!if_none_match_hits(
            &headers(&[&tag[1..tag.len() - 1]]),
            &tag
        ));
        assert!(!if_none_match_hits(&headers(&[&format!("w/{tag}")]), &tag));
    }
}
