use axum::http::header::{self, InvalidHeaderValue};
use axum::http::{HeaderMap, HeaderValue};
use time::Duration;

pub const DEFAULT_COOKIE_NAME: &str = "__Host-hail-console";
pub const SIGN_IN_COOKIE_NAME: &str = "__Host-hail-console-sign-in";
pub const DEFAULT_SESSION_LIFETIME: Duration = Duration::hours(8);
pub const MIN_SESSION_LIFETIME: Duration = Duration::minutes(5);
pub const MAX_SESSION_LIFETIME: Duration = Duration::days(7);
pub const SIGN_IN_LIFETIME: Duration = Duration::minutes(10);
const HOST_PREFIX: &str = "__Host-";
const MAX_NAME_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
}

impl SameSite {
    fn as_str(self) -> &'static str {
        match self {
            SameSite::Strict => "Strict",
            SameSite::Lax => "Lax",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("the console cookie name must start with __Host- and contain only token characters")]
    CookieName,
    #[error("the console session lifetime must be between 5 minutes and 7 days")]
    Lifetime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleSettings {
    cookie_name: String,
    session_lifetime: Duration,
}

impl ConsoleSettings {
    pub fn new(
        cookie_name: &str,
        session_lifetime: Duration,
    ) -> Result<ConsoleSettings, SettingsError> {
        let suffix = cookie_name.strip_prefix(HOST_PREFIX).unwrap_or_default();
        let valid_name = !suffix.is_empty()
            && cookie_name.len() <= MAX_NAME_CHARS
            && cookie_name.bytes().all(is_token_byte);
        if !valid_name {
            return Err(SettingsError::CookieName);
        }
        if !(MIN_SESSION_LIFETIME..=MAX_SESSION_LIFETIME).contains(&session_lifetime) {
            return Err(SettingsError::Lifetime);
        }
        Ok(ConsoleSettings {
            cookie_name: cookie_name.to_owned(),
            session_lifetime,
        })
    }

    pub fn cookie_name(&self) -> &str {
        &self.cookie_name
    }

    pub fn session_lifetime(&self) -> Duration {
        self.session_lifetime
    }
}

impl Default for ConsoleSettings {
    fn default() -> ConsoleSettings {
        ConsoleSettings {
            cookie_name: DEFAULT_COOKIE_NAME.to_owned(),
            session_lifetime: DEFAULT_SESSION_LIFETIME,
        }
    }
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Missing,
    Ambiguous,
    Found(String),
}

pub fn find(headers: &HeaderMap, name: &str) -> Lookup {
    let mut found = None;
    for value in headers.get_all(header::COOKIE) {
        let Ok(text) = value.to_str() else {
            return Lookup::Ambiguous;
        };
        for pair in text.split(';') {
            let Some((key, value)) = pair.trim_matches(' ').split_once('=') else {
                continue;
            };
            if key != name {
                continue;
            }
            if found.is_some() {
                return Lookup::Ambiguous;
            }
            found = Some(value.to_owned());
        }
    }
    found.map_or(Lookup::Missing, Lookup::Found)
}

pub fn set(
    name: &str,
    value: &str,
    max_age: Duration,
    same_site: SameSite,
) -> Result<HeaderValue, InvalidHeaderValue> {
    HeaderValue::try_from(format!(
        "{name}={value}; Max-Age={}; Path=/; Secure; HttpOnly; SameSite={}",
        max_age.whole_seconds().max(0),
        same_site.as_str()
    ))
}

pub fn clear(name: &str, same_site: SameSite) -> Result<HeaderValue, InvalidHeaderValue> {
    set(name, "", Duration::ZERO, same_site)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookies(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(header::COOKIE, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn only_a_single_cookie_with_the_exact_name_is_found() {
        let name = DEFAULT_COOKIE_NAME;
        assert_eq!(find(&cookies(&[]), name), Lookup::Missing);
        assert_eq!(
            find(&cookies(&["__Host-hail-console-sign-in=a; other=b"]), name),
            Lookup::Missing
        );
        assert_eq!(
            find(&cookies(&["other=b; __Host-hail-console=abc"]), name),
            Lookup::Found("abc".to_owned())
        );
        assert_eq!(
            find(
                &cookies(&["__Host-hail-console=a", "__Host-hail-console=b"]),
                name
            ),
            Lookup::Ambiguous
        );
    }

    #[test]
    fn cookies_are_host_only_secure_http_only_and_same_site() {
        let value = set(
            DEFAULT_COOKIE_NAME,
            "abc",
            Duration::hours(1),
            SameSite::Strict,
        )
        .unwrap();
        assert_eq!(
            value,
            "__Host-hail-console=abc; Max-Age=3600; Path=/; Secure; HttpOnly; SameSite=Strict"
        );
        let cleared = clear(SIGN_IN_COOKIE_NAME, SameSite::Lax).unwrap();
        assert_eq!(
            cleared,
            "__Host-hail-console-sign-in=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Lax"
        );
    }

    #[test]
    fn settings_require_the_host_prefix_and_a_bounded_lifetime() {
        assert!(ConsoleSettings::new("__Host-console", Duration::hours(1)).is_ok());
        for name in [
            "console",
            "__Secure-console",
            "__Host-",
            "__Host-a;b",
            "__Host-a b",
        ] {
            assert_eq!(
                ConsoleSettings::new(name, Duration::hours(1)),
                Err(SettingsError::CookieName),
                "{name}"
            );
        }
        assert_eq!(
            ConsoleSettings::new("__Host-console", Duration::minutes(4)),
            Err(SettingsError::Lifetime)
        );
        assert!(ConsoleSettings::new("__Host-console", MAX_SESSION_LIFETIME).is_ok());
        assert_eq!(
            ConsoleSettings::new("__Host-console", MAX_SESSION_LIFETIME + Duration::SECOND),
            Err(SettingsError::Lifetime)
        );
    }
}
