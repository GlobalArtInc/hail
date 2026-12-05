use axum::http::{HeaderMap, header};
use url::Url;

const SEC_FETCH_SITE: &str = "sec-fetch-site";

fn origin_of(issuer: &str) -> Option<String> {
    Url::parse(issuer)
        .ok()
        .map(|url| url.origin().ascii_serialization())
}

pub fn cross_site(headers: &HeaderMap, issuer: &str) -> bool {
    let site = headers.get(SEC_FETCH_SITE);
    if site.is_some_and(|site| site.as_bytes() != b"same-origin") {
        return true;
    }
    match headers.get(header::ORIGIN) {
        None => false,
        Some(origin) if origin.as_bytes() == b"null" => false,
        Some(origin) => origin_of(issuer).is_none_or(|own| own.as_bytes() != origin.as_bytes()),
    }
}
