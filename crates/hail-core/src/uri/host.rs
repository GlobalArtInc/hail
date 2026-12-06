use std::net::{Ipv4Addr, Ipv6Addr};

use crate::uri::{MAX_HOST_LEN, UriError};

const MAX_LABEL_LEN: usize = 63;
const MAX_PORT_DIGITS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HostPort {
    pub host: String,
    pub port: Option<u16>,
}

impl HostPort {
    pub fn render(&self, out: &mut String) {
        out.push_str(&self.host);
        if let Some(port) = self.port {
            out.push(':');
            out.push_str(&port.to_string());
        }
    }
}

pub(super) fn parse_hostport(text: &str) -> Result<HostPort, UriError> {
    if let Some(bracketed) = text.strip_prefix('[') {
        let (literal, after) = bracketed.split_once(']').ok_or(UriError::InvalidHost)?;
        let address: Ipv6Addr = literal.parse().map_err(|_| UriError::InvalidHost)?;
        let port = match after {
            "" => None,
            _ => Some(parse_port(
                after.strip_prefix(':').ok_or(UriError::InvalidHost)?,
            )?),
        };
        return Ok(HostPort {
            host: format!("[{address}]"),
            port,
        });
    }
    let (host, port) = match text.split_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (text, None),
    };
    Ok(HostPort {
        host: parse_host(host)?,
        port,
    })
}

pub(super) fn parse_domain(text: &str) -> Result<String, UriError> {
    if text.is_empty() || text.len() > MAX_HOST_LEN {
        return Err(UriError::InvalidHost);
    }
    let labels: Vec<&str> = text.split('.').collect();
    let valid_labels = labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL_LEN
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    });
    let top_is_alpha = labels
        .last()
        .and_then(|label| label.bytes().next())
        .is_some_and(|byte| byte.is_ascii_alphabetic());
    if !valid_labels || !top_is_alpha {
        return Err(UriError::InvalidHost);
    }
    Ok(text.to_ascii_lowercase())
}

fn parse_host(text: &str) -> Result<String, UriError> {
    if !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        let address: Ipv4Addr = text.parse().map_err(|_| UriError::InvalidHost)?;
        return Ok(address.to_string());
    }
    parse_domain(text)
}

fn parse_port(text: &str) -> Result<u16, UriError> {
    if text.is_empty()
        || text.len() > MAX_PORT_DIGITS
        || !text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(UriError::InvalidPort);
    }
    match text.parse::<u32>() {
        Ok(port @ 1..=65535) => u16::try_from(port).map_err(|_| UriError::InvalidPort),
        _ => Err(UriError::InvalidPort),
    }
}
