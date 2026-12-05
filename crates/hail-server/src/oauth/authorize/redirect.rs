use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use url::form_urlencoded;

use crate::tokens::codes::MAX_REDIRECT_URI_LEN;

pub const DESKTOP_CALLBACK_PATH: &str = "/cb";
pub const IOS_REDIRECT_URI: &str = "dev.globalart.hail:/oauth/callback";
pub const CONSOLE_CALLBACK_PATH: &str = "/console/callback";
pub const MAX_STATE_BYTES: usize = 512;
const IPV4_LOOPBACK: &str = "127.0.0.1";
const IPV6_LOOPBACK: &str = "[::1]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub uri: String,
    pub form_action: String,
}

pub fn console_redirect_uri(issuer: &str) -> String {
    format!("{issuer}{CONSOLE_CALLBACK_PATH}")
}

pub fn registered(client_id: &ClientId, uri: &str, issuer: &str) -> Option<Redirect> {
    if uri.len() > MAX_REDIRECT_URI_LEN {
        return None;
    }
    let form_action = match client_id {
        ClientId::Desktop => loopback(uri, DESKTOP_CALLBACK_PATH)?,
        ClientId::Ios => exact(uri, IOS_REDIRECT_URI)?,
        ClientId::Console if !issuer.is_empty() => exact(uri, &console_redirect_uri(issuer))?,
        _ => return None,
    };
    Some(Redirect {
        uri: uri.to_owned(),
        form_action,
    })
}

fn exact(uri: &str, registered: &str) -> Option<String> {
    if uri != registered {
        return None;
    }
    Some(match registered.split_once("://") {
        Some((scheme, rest)) => {
            let authority = rest.split('/').next().unwrap_or(rest);
            format!("{scheme}://{authority}")
        }
        None => format!("{}:", registered.split(':').next().unwrap_or(registered)),
    })
}

fn port(digits: &str) -> Option<u16> {
    if digits.starts_with('0') {
        return None;
    }
    digits.parse::<u16>().ok()
}

fn loopback(uri: &str, path: &str) -> Option<String> {
    let rest = uri.strip_prefix("http://")?;
    let (host, rest) = [IPV4_LOOPBACK, IPV6_LOOPBACK]
        .into_iter()
        .find_map(|host| rest.strip_prefix(host).map(|rest| (host, rest)))?;
    let (port, rest) = match rest.strip_prefix(':') {
        Some(after) => {
            let end = after
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(after.len());
            let (digits, rest) = after.split_at(end);
            (Some(port(digits)?), rest)
        }
        None => (None, rest),
    };
    if rest != path {
        return None;
    }
    Some(match (host, port) {
        (IPV4_LOOPBACK, Some(port)) => format!("http://{IPV4_LOOPBACK}:{port}"),
        (IPV4_LOOPBACK, None) => format!("http://{IPV4_LOOPBACK}"),
        _ => "http:".to_owned(),
    })
}

pub fn is_state(state: &str) -> bool {
    !state.is_empty()
        && state.len() <= MAX_STATE_BYTES
        && state.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

pub struct Back<'a> {
    pub redirect: &'a Redirect,
    pub state: Option<&'a str>,
    pub issuer: &'a str,
    pub status: StatusCode,
}

impl Back<'_> {
    fn location(&self, pairs: &[(&str, &str)]) -> Option<HeaderValue> {
        let mut query = form_urlencoded::Serializer::new(String::new());
        for (name, value) in pairs {
            query.append_pair(name, value);
        }
        if let Some(state) = self.state {
            query.append_pair("state", state);
        }
        if !self.issuer.is_empty() {
            query.append_pair("iss", self.issuer);
        }
        let separator = if self.redirect.uri.contains('?') {
            '&'
        } else {
            '?'
        };
        HeaderValue::try_from(format!(
            "{}{separator}{}",
            self.redirect.uri,
            query.finish()
        ))
        .ok()
    }

    fn send(&self, location: Option<HeaderValue>) -> Option<Response> {
        let location = location?;
        Some((self.status, [(header::LOCATION, location)]).into_response())
    }

    pub fn code(&self, code: &Secret) -> Option<Response> {
        self.send(self.location(&[("code", code.expose())]))
    }

    pub fn error(&self, error: &str, description: &str) -> Option<Response> {
        self.send(self.location(&[("error", error), ("error_description", description)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISSUER: &str = "https://hail.example.com";

    fn accepted(client_id: ClientId, uri: &str) -> Option<String> {
        registered(&client_id, uri, ISSUER).map(|redirect| redirect.form_action)
    }

    #[test]
    fn the_desktop_client_may_use_any_port_on_a_loopback_literal() {
        assert_eq!(
            accepted(ClientId::Desktop, "http://127.0.0.1:53124/cb").as_deref(),
            Some("http://127.0.0.1:53124")
        );
        assert_eq!(
            accepted(ClientId::Desktop, "http://[::1]:1/cb").as_deref(),
            Some("http:")
        );
        assert!(accepted(ClientId::Desktop, "http://127.0.0.1/cb").is_some());
        for foreign in [
            "http://localhost:5000/cb",
            "http://127.0.0.2:5000/cb",
            "http://127.0.0.10:5000/cb",
            "http://127.0.0.1.evil.example:5000/cb",
            "http://127.0.0.1@evil.example/cb",
            "http://127.0.0.1:80@evil.example/cb",
            "http://127.0.0.1:5000\\@evil.example/cb",
            "https://127.0.0.1:5000/cb",
            "HTTP://127.0.0.1:5000/cb",
            "http://evil.example/cb",
            "http://127.0.0.1:5000/cb/",
            "http://127.0.0.1:5000/cb?x=1",
            "http://127.0.0.1:5000/cb#x",
            "http://127.0.0.1:5000/other",
            "http://127.0.0.1:05000/cb",
            "http://127.0.0.1:0/cb",
            "http://127.0.0.1:65536/cb",
            "http://127.0.0.1:/cb",
            "http://[::2]:5000/cb",
            "http://[::ffff:127.0.0.1]:5000/cb",
        ] {
            assert_eq!(accepted(ClientId::Desktop, foreign), None, "{foreign}");
        }
    }

    #[test]
    fn other_clients_need_their_exact_registered_uri() {
        assert_eq!(
            accepted(ClientId::Ios, IOS_REDIRECT_URI).as_deref(),
            Some("dev.globalart.hail:")
        );
        assert_eq!(
            accepted(
                ClientId::Console,
                "https://hail.example.com/console/callback"
            )
            .as_deref(),
            Some("https://hail.example.com")
        );
        assert_eq!(
            accepted(ClientId::Ios, "dev.globalart.hail:/oauth/callback/x"),
            None
        );
        assert_eq!(
            accepted(ClientId::Console, "https://evil.example/console/callback"),
            None
        );
        assert_eq!(accepted(ClientId::Ios, "http://127.0.0.1:5000/cb"), None);
        assert_eq!(
            accepted(ClientId::Console, "http://127.0.0.1:5000/cb"),
            None
        );
        assert_eq!(accepted(ClientId::Cli, "http://127.0.0.1:5000/cb"), None);
        assert_eq!(accepted(ClientId::Android, IOS_REDIRECT_URI), None);
        assert_eq!(accepted(ClientId::from("hail-tv"), IOS_REDIRECT_URI), None);
        assert_eq!(
            registered(&ClientId::Console, CONSOLE_CALLBACK_PATH, ""),
            None
        );
        let long = format!("http://127.0.0.1:1/cb{}", "a".repeat(MAX_REDIRECT_URI_LEN));
        assert_eq!(accepted(ClientId::Desktop, &long), None);
    }

    #[test]
    fn states_are_visible_ascii_of_bounded_length() {
        assert!(is_state("a b~!"));
        assert!(!is_state(""));
        assert!(!is_state("tab\there"));
        assert!(!is_state("é"));
        assert!(!is_state(&"s".repeat(MAX_STATE_BYTES + 1)));
    }

    #[test]
    fn answers_keep_the_registered_uri_and_add_state_and_issuer() {
        let redirect = registered(&ClientId::Desktop, "http://127.0.0.1:5000/cb", ISSUER).unwrap();
        let back = Back {
            redirect: &redirect,
            state: Some("s&t=1"),
            issuer: ISSUER,
            status: StatusCode::FOUND,
        };
        let response = back.error("invalid_request", "bad request").unwrap();
        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(
            response.headers()[header::LOCATION],
            "http://127.0.0.1:5000/cb?error=invalid_request&error_description=bad+request&state=s%26t%3D1&iss=https%3A%2F%2Fhail.example.com"
        );
    }
}
