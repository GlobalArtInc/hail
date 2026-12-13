use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

use crate::error::{EngineError, Limit};

pub const MAX_URI_LEN: usize = 256;
pub(crate) const MAX_USER_LEN: usize = 64;
const MAX_HOST_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;
const ESCAPED_HASH: &str = "%23";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scheme {
    Sip,
    Sips,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    host: String,
    port: Option<u16>,
}

impl Endpoint {
    pub(crate) fn parse(text: &str, what: &'static str) -> Result<Endpoint, EngineError> {
        if text.len() > MAX_URI_LEN {
            return Err(EngineError::LimitExceeded(Limit::UriLength));
        }
        let (host, port) = split_host_port(text).ok_or(EngineError::InvalidArgument(what))?;
        let host = parse_host(host).ok_or(EngineError::InvalidArgument(what))?;
        Ok(Endpoint { host, port })
    }

    pub(crate) fn with_default_port(mut self, port: Option<u16>) -> Endpoint {
        if self.port.is_none() {
            self.port = port;
        }
        self
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.host)?;
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SipUri {
    pub(crate) scheme: Scheme,
    pub(crate) user: Option<String>,
    pub(crate) endpoint: Endpoint,
}

impl SipUri {
    pub(crate) fn parse(text: &str, what: &'static str) -> Result<SipUri, EngineError> {
        SipUri::parse_with(text, what, parse_user)
    }

    pub(crate) fn parse_target(text: &str, what: &'static str) -> Result<SipUri, EngineError> {
        SipUri::parse_with(text, what, parse_target_user)
    }

    fn parse_with(
        text: &str,
        what: &'static str,
        check_user: fn(&str) -> Option<String>,
    ) -> Result<SipUri, EngineError> {
        if text.len() > MAX_URI_LEN {
            return Err(EngineError::LimitExceeded(Limit::UriLength));
        }
        let invalid = EngineError::InvalidArgument(what);
        let (scheme, rest) = split_scheme(text).ok_or(invalid.clone())?;
        let (user, hostport) = match rest.rsplit_once('@') {
            Some((name, hostport)) => (Some(check_user(name).ok_or(invalid.clone())?), hostport),
            None => (None, rest),
        };
        let (host, port) = split_host_port(hostport).ok_or(invalid.clone())?;
        let host = parse_host(host).ok_or(invalid)?;
        Ok(SipUri {
            scheme,
            user,
            endpoint: Endpoint { host, port },
        })
    }
}

impl fmt::Display for SipUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.scheme {
            Scheme::Sip => "sip:",
            Scheme::Sips => "sips:",
        })?;
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        write!(f, "{}", self.endpoint)
    }
}

pub(crate) fn parse_user(text: &str) -> Option<String> {
    let valid = !text.is_empty() && text.len() <= MAX_USER_LEN && text.bytes().all(user_byte);
    valid.then(|| text.to_owned())
}

fn parse_target_user(text: &str) -> Option<String> {
    let valid = !text.is_empty()
        && text.len() <= MAX_USER_LEN
        && text
            .split(ESCAPED_HASH)
            .all(|piece| piece.bytes().all(user_byte));
    valid.then(|| text.to_owned())
}

pub(crate) fn parse_auth_user(text: &str) -> Option<String> {
    let valid = !text.is_empty()
        && text.len() <= MAX_USER_LEN
        && text.bytes().all(|b| user_byte(b) || b == b'@');
    valid.then(|| text.to_owned())
}

fn user_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' | b'+'
        )
}

fn split_scheme(text: &str) -> Option<(Scheme, &str)> {
    let (scheme, rest) = text.split_once(':')?;
    if scheme.eq_ignore_ascii_case("sip") {
        Some((Scheme::Sip, rest))
    } else if scheme.eq_ignore_ascii_case("sips") {
        Some((Scheme::Sips, rest))
    } else {
        None
    }
}

fn split_host_port(text: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = text.strip_prefix('[') {
        let (inner, after) = rest.split_once(']')?;
        let port = match after {
            "" => None,
            _ => Some(parse_port(after.strip_prefix(':')?)?),
        };
        return Some((&text[..inner.len() + 2], port));
    }
    match text.split_once(':') {
        Some((host, port)) => Some((host, Some(parse_port(port)?))),
        None => Some((text, None)),
    }
}

fn parse_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok().filter(|port| *port != 0)
}

fn parse_host(text: &str) -> Option<String> {
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        return inner
            .parse::<Ipv6Addr>()
            .ok()
            .map(|addr| format!("[{addr}]"));
    }
    if text.is_empty() || text.len() > MAX_HOST_LEN {
        return None;
    }
    if text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return text.parse::<Ipv4Addr>().ok().map(|addr| addr.to_string());
    }
    let labels_valid = text.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL_LEN
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    labels_valid.then(|| text.to_ascii_lowercase())
}
