use std::sync::Arc;
use std::time::Duration;

use reqwest::StatusCode;
use url::Url;

use crate::auth::http::Reply;
use crate::auth::{AuthError, Session};
use crate::avatar::entry::{self, MAX_AGE_SECS};
use crate::avatar::{MAX_IMAGE_BYTES, NEGATIVE_TTL, check};

const ENDPOINT: &str = "avatar";
const PATH_START: &str = "/api/v1/users/";
const PATH_END: &str = "/avatar";
const VERSION: &str = "v";
const JPEG: &str = "image/jpeg";
pub(crate) const MAX_MISSING_SECS: u64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Caching {
    max_age: Option<u64>,
    no_store: bool,
    no_cache: bool,
}

pub(crate) fn caching(header: Option<&str>) -> Caching {
    let mut caching = Caching::default();
    let mut ages = 0;
    for directive in header.unwrap_or_default().split(',') {
        let (name, value) = match directive.split_once('=') {
            Some((name, value)) => (name.trim(), Some(value.trim().trim_matches('"'))),
            None => (directive.trim(), None),
        };
        if name.eq_ignore_ascii_case("no-store") {
            caching.no_store = true;
        } else if name.eq_ignore_ascii_case("no-cache") {
            caching.no_cache = true;
        } else if name.eq_ignore_ascii_case("max-age") {
            ages += 1;
            caching.max_age = value
                .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .map(|digits| digits.parse::<u64>().unwrap_or(u64::MAX));
        }
    }
    if ages > 1 {
        caching.max_age = Some(0);
    }
    caching
}

impl Caching {
    fn lifetime(self, cap: u64, fallback: u64) -> u64 {
        if self.no_cache {
            return 0;
        }
        self.max_age.unwrap_or(fallback).min(cap)
    }
}

pub(crate) enum Answer {
    Image {
        bytes: Arc<[u8]>,
        etag: Option<String>,
        max_age: u64,
        store: bool,
    },
    Unchanged {
        etag: Option<String>,
        max_age: u64,
        store: bool,
    },
    Missing {
        max_age: u64,
        store: bool,
    },
    Refused,
    Limited {
        retry_after: Option<Duration>,
    },
    Failed,
    Ended,
}

pub(crate) fn url_for(base: &Url, user_id: &str, token: &str) -> Option<Url> {
    if !check::is_user_id(user_id) || !check::is_token(token) {
        return None;
    }
    let path = format!("{PATH_START}{user_id}{PATH_END}");
    let mut url = base.clone();
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    url.query_pairs_mut().append_pair(VERSION, token);
    (url.origin() == base.origin() && url.path() == path).then_some(url)
}

fn is_jpeg_type(value: Option<&str>) -> bool {
    value
        .and_then(|value| value.split(';').next())
        .is_some_and(|essence| essence.trim().eq_ignore_ascii_case(JPEG))
}

fn classify(reply: Reply, sent_tag: bool) -> Answer {
    let caching = caching(reply.cache_control.as_deref());
    let store = !caching.no_store;
    let etag = reply.etag.filter(|tag| entry::usable_etag(tag));
    match reply.status {
        StatusCode::OK => {
            if !is_jpeg_type(reply.content_type.as_deref()) || !entry::is_jpeg(&reply.body) {
                tracing::info!("an avatar answer that is not a JPEG was dropped");
                return Answer::Refused;
            }
            Answer::Image {
                bytes: Arc::from(&reply.body[..]),
                etag,
                max_age: caching.lifetime(MAX_AGE_SECS, 0),
                store,
            }
        }
        StatusCode::NOT_MODIFIED if sent_tag => Answer::Unchanged {
            etag,
            max_age: caching.lifetime(MAX_AGE_SECS, 0),
            store,
        },
        StatusCode::NOT_FOUND => Answer::Missing {
            max_age: caching.lifetime(MAX_MISSING_SECS, NEGATIVE_TTL.as_secs()),
            store,
        },
        StatusCode::TOO_MANY_REQUESTS => Answer::Limited {
            retry_after: reply.retry_after,
        },
        StatusCode::UNAUTHORIZED => Answer::Failed,
        status if status.is_server_error() => Answer::Failed,
        status => {
            tracing::info!(status = status.as_u16(), "an avatar answer was refused");
            Answer::Refused
        }
    }
}

fn session_failure(error: &AuthError) -> Answer {
    match error {
        AuthError::SessionEnded | AuthError::SignedOut => Answer::Ended,
        _ => {
            tracing::debug!("the session could not authorise an avatar request");
            Answer::Failed
        }
    }
}

fn request_failure(error: &AuthError) -> Answer {
    match error {
        AuthError::ResponseTooLarge { .. } => {
            tracing::info!("an avatar answer over 256 KiB was dropped");
            Answer::Refused
        }
        _ => {
            tracing::debug!("an avatar request failed");
            Answer::Failed
        }
    }
}

pub(crate) async fn fetch(session: &Session, url: &Url, tag: Option<&str>) -> Answer {
    let http = session.client().http();
    let token = match session.access_token().await {
        Ok(token) => token,
        Err(error) => return session_failure(&error),
    };
    let reply = match http
        .get_image(url, ENDPOINT, &token, tag, MAX_IMAGE_BYTES)
        .await
    {
        Ok(reply) => reply,
        Err(error) => return request_failure(&error),
    };
    if reply.status != StatusCode::UNAUTHORIZED {
        return classify(reply, tag.is_some());
    }
    let token = match session.refresh_after_rejection(&token).await {
        Ok(token) => token,
        Err(error) => return session_failure(&error),
    };
    match http
        .get_image(url, ENDPOINT, &token, tag, MAX_IMAGE_BYTES)
        .await
    {
        Ok(reply) => classify(reply, tag.is_some()),
        Err(error) => request_failure(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e";
    const TOKEN: &str = "h0123456789abcdef";

    #[test]
    fn the_url_is_built_from_the_session_origin_the_user_id_and_the_token_only() {
        for base in [
            "https://hail.example.org",
            "https://hail.example.org/tenant/?q=1#frag",
            "http://127.0.0.1:8080/",
        ] {
            let base = Url::parse(base).unwrap();
            let url = url_for(&base, ID, TOKEN).unwrap();
            assert_eq!(url.origin(), base.origin());
            assert_eq!(url.path(), format!("/api/v1/users/{ID}/avatar"));
            assert_eq!(url.query(), Some("v=h0123456789abcdef"));
            assert_eq!(url.fragment(), None);
        }
        let base = Url::parse("https://hail.example.org").unwrap();
        for (id, token) in [
            ("../../oauth/token", TOKEN),
            (ID, "h0123456789abcde/"),
            ("0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e?x", TOKEN),
            ("0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d%2e", TOKEN),
            (ID, ""),
        ] {
            assert!(url_for(&base, id, token).is_none(), "{id} {token}");
        }
    }

    #[test]
    fn cache_control_gives_the_max_age_and_the_storage_rules() {
        let cases = [
            (
                "private, max-age=31536000, immutable",
                Some(31_536_000),
                false,
                false,
            ),
            ("private, Max-Age=60", Some(60), false, false),
            ("max-age=\"86400\"", Some(86_400), false, false),
            ("max-age=-1", None, false, false),
            ("max-age=abc", None, false, false),
            ("max-age=60, max-age=86400", Some(0), false, false),
            ("no-store", None, true, false),
            ("no-cache, max-age=60", Some(60), false, true),
            ("", None, false, false),
        ];
        for (header, max_age, no_store, no_cache) in cases {
            assert_eq!(
                caching(Some(header)),
                Caching {
                    max_age,
                    no_store,
                    no_cache
                },
                "{header}"
            );
        }
        assert_eq!(
            caching(Some("max-age=99999999999999999999")).lifetime(60, 1),
            60
        );
        assert_eq!(caching(None).lifetime(60, 1), 1);
        assert_eq!(caching(Some("no-cache")).lifetime(60, 1), 0);
    }

    #[test]
    fn only_an_image_jpeg_media_type_passes() {
        assert!(is_jpeg_type(Some("image/jpeg")));
        assert!(is_jpeg_type(Some("Image/JPEG; charset=binary")));
        for bad in ["image/png", "image/jpeg2", "text/html", "", "image/svg+xml"] {
            assert!(!is_jpeg_type(Some(bad)), "{bad}");
        }
        assert!(!is_jpeg_type(None));
    }
}
