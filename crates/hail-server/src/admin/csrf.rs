use axum::http::{HeaderMap, HeaderName, Method, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use ring::hmac;
use subtle::ConstantTimeEq;

pub const CSRF_HEADER: HeaderName = HeaderName::from_static("x-csrf-token");
const FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
const SAME_ORIGIN: &str = "same-origin";
const LABEL: &[u8] = b"hail-console-csrf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsrfFailure {
    Origin,
    FetchSite,
    Token,
}

impl CsrfFailure {
    pub fn label(self) -> &'static str {
        match self {
            CsrfFailure::Origin => "origin",
            CsrfFailure::FetchSite => "fetch_site",
            CsrfFailure::Token => "token",
        }
    }
}

pub fn is_safe(method: &Method) -> bool {
    *method == Method::GET || *method == Method::HEAD
}

pub fn token(session_secret: &str) -> Secret {
    let key = hmac::Key::new(hmac::HMAC_SHA256, session_secret.as_bytes());
    Secret::new(URL_SAFE_NO_PAD.encode(hmac::sign(&key, LABEL).as_ref()))
}

enum Single<'a> {
    Absent,
    Invalid,
    Value(&'a str),
}

fn single<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Single<'a> {
    let mut values = headers.get_all(name).iter();
    let Some(value) = values.next() else {
        return Single::Absent;
    };
    if values.next().is_some() {
        return Single::Invalid;
    }
    value.to_str().map_or(Single::Invalid, Single::Value)
}

pub fn check(headers: &HeaderMap, origin: &str, expected: &Secret) -> Result<(), CsrfFailure> {
    match single(headers, &header::ORIGIN) {
        Single::Value(value) if value == origin => {}
        _ => return Err(CsrfFailure::Origin),
    }
    match single(headers, &FETCH_SITE) {
        Single::Absent => {}
        Single::Value(value) if value == SAME_ORIGIN => {}
        _ => return Err(CsrfFailure::FetchSite),
    }
    match single(headers, &CSRF_HEADER) {
        Single::Value(value)
            if bool::from(value.as_bytes().ct_eq(expected.expose().as_bytes())) =>
        {
            Ok(())
        }
        _ => Err(CsrfFailure::Token),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    const ORIGIN: &str = "https://hail.example.com";
    const SECRET: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn headers(pairs: &[(&HeaderName, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn the_token_is_fixed_per_session_and_differs_between_sessions() {
        let first = token(SECRET);
        assert_eq!(first, token(SECRET));
        assert_ne!(first, token("BAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"));
        assert_eq!(first.expose().len(), 43);
        assert!(!first.expose().contains(SECRET));
    }

    #[test]
    fn unsafe_requests_need_the_origin_the_fetch_site_and_the_token() {
        let expected = token(SECRET);
        let good = expected.expose();
        let accepted = [
            headers(&[(&header::ORIGIN, ORIGIN), (&CSRF_HEADER, good)]),
            headers(&[
                (&header::ORIGIN, ORIGIN),
                (&FETCH_SITE, SAME_ORIGIN),
                (&CSRF_HEADER, good),
            ]),
        ];
        for headers in accepted {
            assert_eq!(check(&headers, ORIGIN, &expected), Ok(()));
        }
        let refused = [
            (headers(&[(&CSRF_HEADER, good)]), CsrfFailure::Origin),
            (
                headers(&[
                    (&header::ORIGIN, "https://evil.example"),
                    (&CSRF_HEADER, good),
                ]),
                CsrfFailure::Origin,
            ),
            (
                headers(&[(&header::ORIGIN, "null"), (&CSRF_HEADER, good)]),
                CsrfFailure::Origin,
            ),
            (
                headers(&[
                    (&header::ORIGIN, ORIGIN),
                    (&header::ORIGIN, ORIGIN),
                    (&CSRF_HEADER, good),
                ]),
                CsrfFailure::Origin,
            ),
            (
                headers(&[
                    (&header::ORIGIN, ORIGIN),
                    (&FETCH_SITE, "same-site"),
                    (&CSRF_HEADER, good),
                ]),
                CsrfFailure::FetchSite,
            ),
            (
                headers(&[
                    (&header::ORIGIN, ORIGIN),
                    (&FETCH_SITE, "cross-site"),
                    (&CSRF_HEADER, good),
                ]),
                CsrfFailure::FetchSite,
            ),
            (headers(&[(&header::ORIGIN, ORIGIN)]), CsrfFailure::Token),
            (
                headers(&[(&header::ORIGIN, ORIGIN), (&CSRF_HEADER, &good[1..])]),
                CsrfFailure::Token,
            ),
            (
                headers(&[
                    (&header::ORIGIN, ORIGIN),
                    (&CSRF_HEADER, good),
                    (&CSRF_HEADER, good),
                ]),
                CsrfFailure::Token,
            ),
        ];
        for near in [
            "https://hail.example.com.evil.example",
            "https://hail.example.comx",
            "http://hail.example.com",
            "https://hail.example.com:444",
            "https://hail.example.com:443",
            "https://hail.example.com/",
            "https://HAIL.example.com",
            "https://evil.hail.example.com",
            "https://example.com",
            "hail.example.com",
            " https://hail.example.com",
        ] {
            let headers = headers(&[(&header::ORIGIN, near), (&CSRF_HEADER, good)]);
            assert_eq!(
                check(&headers, ORIGIN, &expected),
                Err(CsrfFailure::Origin),
                "{near}"
            );
        }
        for (headers, failure) in refused {
            assert_eq!(
                check(&headers, ORIGIN, &expected),
                Err(failure),
                "{failure:?}"
            );
        }
    }

    #[test]
    fn only_get_and_head_are_safe() {
        assert!(is_safe(&Method::GET));
        assert!(is_safe(&Method::HEAD));
        for method in [
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ] {
            assert!(!is_safe(&method));
        }
    }
}
