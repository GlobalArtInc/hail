use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

use hail_core::provisioning::{Line, SipCredentials};
use hail_proto::profile::{
    Account, Codec as ProfileCodec, CredentialMode, Dtmf, NatMode, Srtp, Transport,
};
use hail_sip::{AccountConfig, Codec, DtmfMode, Secret, SrtpMode, Transport as SipTransport};

const EDGE_REGISTER_EXPIRES: u32 = 600;
const MAX_HOST_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    CaPins,
    Registrar,
    NoRegister,
    EdgeMode,
    EdgeUri,
    Codecs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EdgeAddress {
    host: String,
    port: Option<u16>,
}

impl EdgeAddress {
    fn route(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.host),
            None => self.host.clone(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::CaPins => {
                "the line pins certificate authorities, which the engine cannot enforce"
            }
            Refusal::Registrar => {
                "the line names a separate registrar, which the engine cannot use"
            }
            Refusal::NoRegister => "the line must not register, which the engine cannot do",
            Refusal::EdgeMode => {
                "the line names a Hail edge without the edge credential mode, or the reverse"
            }
            Refusal::EdgeUri => "the line's Hail edge address is not a TLS SIP address with a host",
            Refusal::Codecs => "the line allows no audio codec the engine supports",
        })
    }
}

pub(crate) fn account_config(
    line: &Line,
    credentials: SipCredentials,
) -> Result<AccountConfig, Refusal> {
    let account = &line.account;
    let server = &account.sip_server;
    if !server.ca_pins.is_empty() {
        return Err(Refusal::CaPins);
    }
    if server.registrar.is_some() {
        return Err(Refusal::Registrar);
    }
    if !server.register {
        return Err(Refusal::NoRegister);
    }
    let edge = edge_address(account)?;
    let codecs = codecs(line)?;
    let SipCredentials {
        auth_user,
        password,
        realm: _,
    } = credentials;
    let aor = match &edge {
        Some(edge) => format!("sip:{auth_user}@{}", edge.host),
        None => account.aor.clone(),
    };
    let mut config = AccountConfig::new(aor, Secret::new(password.expose().to_owned()));
    drop(password);
    config.auth_user = Some(auth_user).filter(|name| !name.is_empty());
    config.port = server.port;
    config.transport = match server.transport {
        Transport::Udp => SipTransport::Udp,
        Transport::Tcp => SipTransport::Tcp,
        Transport::Tls | Transport::Auto => SipTransport::Tls,
    };
    config.srtp = match (line.policy.srtp_required, server.srtp) {
        (Some(true), _) | (_, Srtp::Required) => SrtpMode::Required,
        (_, Srtp::Optional) => SrtpMode::Optional,
        (_, Srtp::Off) => SrtpMode::Off,
    };
    config.outbound_proxy = server.outbound_proxy.clone();
    config.register_expires = server.register_expires;
    config.stun_server = match server.nat.mode {
        NatMode::Stun => server.nat.urls.first().cloned(),
        NatMode::None | NatMode::Ice | NatMode::Turn => None,
    };
    config.codecs = codecs;
    config.dtmf_mode = match server.dtmf {
        Dtmf::Rfc2833 => DtmfMode::Rfc4733,
        Dtmf::Info => DtmfMode::SipInfo,
        Dtmf::Inband => DtmfMode::Auto,
    };
    if let Some(edge) = edge {
        config.port = edge.port;
        config.transport = SipTransport::Tls;
        config.outbound_proxy = Some(edge.route());
        config.register_expires = EDGE_REGISTER_EXPIRES;
    }
    Ok(config)
}

fn edge_address(account: &Account) -> Result<Option<EdgeAddress>, Refusal> {
    match (
        account.credential_mode == CredentialMode::Edge,
        &account.edge,
    ) {
        (false, None) => Ok(None),
        (true, Some(edge)) => edge_uri(&edge.uri).map(Some).ok_or(Refusal::EdgeUri),
        (true, None) | (false, Some(_)) => Err(Refusal::EdgeMode),
    }
}

fn edge_uri(uri: &str) -> Option<EdgeAddress> {
    let (scheme, rest) = uri.split_once(':')?;
    let (hostport, tls) = match rest.split_once(';') {
        Some((hostport, params)) if params.eq_ignore_ascii_case("transport=tls") => {
            (hostport, true)
        }
        Some(_) => return None,
        None => (rest, false),
    };
    let secure = scheme.eq_ignore_ascii_case("sips") || (tls && scheme.eq_ignore_ascii_case("sip"));
    if !secure {
        return None;
    }
    let (host, port) = match hostport.strip_prefix('[') {
        Some(bracketed) => {
            let (inner, after) = bracketed.split_once(']')?;
            let port = match after {
                "" => None,
                after => Some(after.strip_prefix(':')?),
            };
            (format!("[{}]", inner.parse::<Ipv6Addr>().ok()?), port)
        }
        None => match hostport.split_once(':') {
            Some((host, port)) => (dns_or_ipv4(host)?, Some(port)),
            None => (dns_or_ipv4(hostport)?, None),
        },
    };
    let port = match port {
        Some(text) => Some(edge_port(text)?),
        None => None,
    };
    Some(EdgeAddress { host, port })
}

fn dns_or_ipv4(host: &str) -> Option<String> {
    if host.is_empty() || host.len() > MAX_HOST_LEN {
        return None;
    }
    if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return host
            .parse::<Ipv4Addr>()
            .ok()
            .map(|address| address.to_string());
    }
    let labels = host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL_LEN
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    labels.then(|| host.to_ascii_lowercase())
}

fn edge_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok().filter(|port| *port != 0)
}

fn codecs(line: &Line) -> Result<Vec<Codec>, Refusal> {
    let Some(list) = line
        .policy
        .codecs
        .as_ref()
        .filter(|list| !list.audio.is_empty())
    else {
        return Ok(Codec::DEFAULT_ORDER.to_vec());
    };
    let mut codecs = Vec::new();
    for codec in &list.audio {
        let mapped = match codec {
            ProfileCodec::Opus => Codec::Opus,
            ProfileCodec::G722 => Codec::G722,
            ProfileCodec::Pcmu => Codec::Pcmu,
            ProfileCodec::Pcma => Codec::Pcma,
            ProfileCodec::Vp8 | ProfileCodec::H264 => continue,
        };
        if !codecs.contains(&mapped) {
            codecs.push(mapped);
        }
    }
    if codecs.is_empty() {
        Err(Refusal::Codecs)
    } else {
        Ok(codecs)
    }
}

#[cfg(test)]
#[path = "mapping_tests.rs"]
mod tests;
