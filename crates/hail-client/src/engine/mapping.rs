use std::fmt;

use hail_core::provisioning::{Line, SipCredentials};
use hail_proto::profile::{Codec as ProfileCodec, CredentialMode, Dtmf, NatMode, Srtp, Transport};
use hail_sip::{AccountConfig, Codec, DtmfMode, Secret, SrtpMode, Transport as SipTransport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    CaPins,
    Registrar,
    NoRegister,
    Edge,
    Codecs,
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
            Refusal::Edge => "the line goes through a Hail edge, which this client cannot use",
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
    if account.credential_mode == CredentialMode::Edge || account.edge.is_some() {
        return Err(Refusal::Edge);
    }
    let codecs = codecs(line)?;
    let SipCredentials {
        auth_user,
        password,
        realm: _,
    } = credentials;
    let mut config = AccountConfig::new(
        account.aor.clone(),
        Secret::new(password.expose().to_owned()),
    );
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
    Ok(config)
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
