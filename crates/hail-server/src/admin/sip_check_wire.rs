use std::num::NonZeroU16;

use hail_proto::Timestamp;
use hail_proto::admin::{
    SipCheckAdvice, SipCheckAdviceCode, SipCheckOverall, SipCheckResolution,
    SipCheckResolutionError, SipCheckResolutionMethod, SipCheckTarget, SipCheckTls,
    SipCheckTransport, SipProbe, SipProbeClass, SipProbeOutcome, SipServerCheck,
    SipServerCheckRequest, SipTlsVerdict,
};
use hail_proto::profile::{SipServer, Srtp, Transport};
use hail_sipcheck as check;
use serde_json::{Map, Value};

use super::fields::Fields;
use super::problem::Problem;
use super::sip_rules::MAX_HOST_CHARS;
use super::sip_server_fields::{ca_pins, host};

pub fn parse_request(map: Map<String, Value>) -> Result<SipServerCheckRequest, Problem<'static>> {
    let mut f = Fields::new(map);
    let domain = f.text("domain", MAX_HOST_CHARS);
    let domain = host(&mut f, "domain", domain);
    let port = f.nullable_integer("port", 1, 65535);
    let transport = f.choice("transport");
    let srtp = f.choice("srtp");
    let allow_self_signed = f.boolean("allow_self_signed");
    let ca_pins = ca_pins(&mut f);
    let value = (|| {
        Some(SipServerCheckRequest {
            domain: domain?,
            port: port?.and_then(|port| u16::try_from(port).ok()),
            transport: transport?,
            srtp: srtp?,
            allow_self_signed: allow_self_signed?,
            ca_pins: ca_pins?,
        })
    })();
    f.finish(value)
}

pub fn saved(server: &SipServer) -> SipServerCheckRequest {
    SipServerCheckRequest {
        domain: server.domain.clone(),
        port: server.port,
        transport: server.transport,
        srtp: server.srtp,
        allow_self_signed: server.allow_self_signed,
        ca_pins: server.ca_pins.clone(),
    }
}

pub fn to_check(request: &SipServerCheckRequest) -> check::CheckRequest {
    check::CheckRequest {
        domain: request.domain.clone(),
        port: request.port.and_then(NonZeroU16::new),
        transport: match request.transport {
            Transport::Auto => check::Transport::Auto,
            Transport::Udp => check::Transport::Udp,
            Transport::Tcp => check::Transport::Tcp,
            Transport::Tls => check::Transport::Tls,
        },
        srtp: match request.srtp {
            Srtp::Off => check::Srtp::Off,
            Srtp::Optional => check::Srtp::Optional,
            Srtp::Required => check::Srtp::Required,
        },
        allow_self_signed: request.allow_self_signed,
        ca_pins: request.ca_pins.iter().map(|pin| *pin.digest()).collect(),
    }
}

fn transport(value: check::ProbeTransport) -> SipCheckTransport {
    match value {
        check::ProbeTransport::Udp => SipCheckTransport::Udp,
        check::ProbeTransport::Tcp => SipCheckTransport::Tcp,
        check::ProbeTransport::Tls => SipCheckTransport::Tls,
    }
}

fn resolution(value: &check::Resolution) -> SipCheckResolution {
    SipCheckResolution {
        method: match value.method {
            check::ResolutionMethod::ExplicitPort => SipCheckResolutionMethod::ExplicitPort,
            check::ResolutionMethod::Srv => SipCheckResolutionMethod::Srv,
            check::ResolutionMethod::Address => SipCheckResolutionMethod::Address,
        },
        error: value.error.map(|error| match error {
            check::ResolutionError::NotFound => SipCheckResolutionError::NotFound,
            check::ResolutionError::Timeout => SipCheckResolutionError::Timeout,
            check::ResolutionError::Failed => SipCheckResolutionError::Failed,
        }),
        naptr: value.naptr.iter().copied().map(transport).collect(),
    }
}

fn probe(value: check::Probe) -> SipProbe {
    SipProbe {
        outcome: match value.outcome {
            check::Outcome::Answered => SipProbeOutcome::Answered,
            check::Outcome::Timeout => SipProbeOutcome::Timeout,
            check::Outcome::Refused => SipProbeOutcome::Refused,
            check::Outcome::Unreachable => SipProbeOutcome::Unreachable,
            check::Outcome::TlsFailed => SipProbeOutcome::TlsFailed,
            check::Outcome::BlockedByGuard => SipProbeOutcome::BlockedByGuard,
            check::Outcome::InvalidResponse => SipProbeOutcome::InvalidResponse,
        },
        status: value.status,
        class: value.class.map(|class| match class {
            check::Class::Alive => SipProbeClass::Alive,
            check::Class::Challenge => SipProbeClass::Challenge,
            check::Class::OpenRegistrar => SipProbeClass::OpenRegistrar,
            check::Class::Forbidden => SipProbeClass::Forbidden,
            check::Class::UnknownUser => SipProbeClass::UnknownUser,
            check::Class::ServerError => SipProbeClass::ServerError,
            check::Class::Other => SipProbeClass::Other,
        }),
    }
}

fn tls(value: check::TlsResult) -> SipCheckTls {
    SipCheckTls {
        verdict: match value.verdict {
            check::TlsVerdict::Valid => SipTlsVerdict::Valid,
            check::TlsVerdict::NameMismatch => SipTlsVerdict::NameMismatch,
            check::TlsVerdict::Expired => SipTlsVerdict::Expired,
            check::TlsVerdict::NotYetValid => SipTlsVerdict::NotYetValid,
            check::TlsVerdict::UntrustedIssuer => SipTlsVerdict::UntrustedIssuer,
            check::TlsVerdict::SelfSigned => SipTlsVerdict::SelfSigned,
            check::TlsVerdict::PinMismatch => SipTlsVerdict::PinMismatch,
            check::TlsVerdict::HandshakeFailed => SipTlsVerdict::HandshakeFailed,
        },
        accepted_by_policy: value.accepted_by_policy,
    }
}

fn target(value: &check::TargetReport) -> SipCheckTarget {
    SipCheckTarget {
        transport: transport(value.transport),
        host: value.host.clone(),
        address: value.address.to_string(),
        port: value.port,
        options: probe(value.options),
        register: probe(value.register),
        tls: value.tls.map(tls),
        round_trip_ms: value.round_trip_ms,
    }
}

fn advice_code(code: check::AdviceCode) -> SipCheckAdviceCode {
    match code {
        check::AdviceCode::DnsFailure => SipCheckAdviceCode::DnsFailure,
        check::AdviceCode::GuardBlocked => SipCheckAdviceCode::GuardBlocked,
        check::AdviceCode::NoTargetAnswers => SipCheckAdviceCode::NoTargetAnswers,
        check::AdviceCode::EffectiveTransportRejected => {
            SipCheckAdviceCode::EffectiveTransportRejected
        }
        check::AdviceCode::EffectiveTransportUnreachable => {
            SipCheckAdviceCode::EffectiveTransportUnreachable
        }
        check::AdviceCode::SrtpRequiresTls => SipCheckAdviceCode::SrtpRequiresTls,
        check::AdviceCode::TlsNameMismatch => SipCheckAdviceCode::TlsNameMismatch,
        check::AdviceCode::TlsUntrustedIssuer => SipCheckAdviceCode::TlsUntrustedIssuer,
        check::AdviceCode::TlsCertificateExpired => SipCheckAdviceCode::TlsCertificateExpired,
        check::AdviceCode::OpenRegistrar => SipCheckAdviceCode::OpenRegistrar,
        check::AdviceCode::AllOk => SipCheckAdviceCode::AllOk,
    }
}

fn overall(value: check::Overall) -> SipCheckOverall {
    match value {
        check::Overall::Ok => SipCheckOverall::Ok,
        check::Overall::Degraded => SipCheckOverall::Degraded,
        check::Overall::Failed => SipCheckOverall::Failed,
    }
}

pub fn report(value: &check::Report, checked_at: Timestamp) -> SipServerCheck {
    SipServerCheck {
        checked_at,
        domain: value.domain.clone(),
        effective_transport: transport(value.effective_transport),
        srtp: match value.srtp {
            check::Srtp::Off => Srtp::Off,
            check::Srtp::Optional => Srtp::Optional,
            check::Srtp::Required => Srtp::Required,
        },
        resolution: resolution(&value.resolution),
        targets: value.targets.iter().map(target).collect(),
        advice: value
            .advice
            .iter()
            .map(|item| SipCheckAdvice {
                code: advice_code(item.code),
                transports: item.transports.iter().copied().map(transport).collect(),
            })
            .collect(),
        overall: overall(value.overall),
    }
}

pub fn transport_name(value: Transport) -> &'static str {
    match value {
        Transport::Auto => "auto",
        Transport::Udp => "udp",
        Transport::Tcp => "tcp",
        Transport::Tls => "tls",
    }
}

pub fn overall_name(value: check::Overall) -> &'static str {
    match value {
        check::Overall::Ok => "ok",
        check::Overall::Degraded => "degraded",
        check::Overall::Failed => "failed",
    }
}

pub fn advice_name(code: check::AdviceCode) -> &'static str {
    match code {
        check::AdviceCode::DnsFailure => "dns_failure",
        check::AdviceCode::GuardBlocked => "guard_blocked",
        check::AdviceCode::NoTargetAnswers => "no_target_answers",
        check::AdviceCode::EffectiveTransportRejected => "effective_transport_rejected",
        check::AdviceCode::EffectiveTransportUnreachable => "effective_transport_unreachable",
        check::AdviceCode::SrtpRequiresTls => "srtp_requires_tls",
        check::AdviceCode::TlsNameMismatch => "tls_name_mismatch",
        check::AdviceCode::TlsUntrustedIssuer => "tls_untrusted_issuer",
        check::AdviceCode::TlsCertificateExpired => "tls_certificate_expired",
        check::AdviceCode::OpenRegistrar => "open_registrar",
        check::AdviceCode::AllOk => "all_ok",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn audit_names_are_the_wire_codes() {
        for code in [
            check::AdviceCode::DnsFailure,
            check::AdviceCode::GuardBlocked,
            check::AdviceCode::NoTargetAnswers,
            check::AdviceCode::EffectiveTransportRejected,
            check::AdviceCode::EffectiveTransportUnreachable,
            check::AdviceCode::SrtpRequiresTls,
            check::AdviceCode::TlsNameMismatch,
            check::AdviceCode::TlsUntrustedIssuer,
            check::AdviceCode::TlsCertificateExpired,
            check::AdviceCode::OpenRegistrar,
            check::AdviceCode::AllOk,
        ] {
            assert_eq!(json!(advice_code(code)), json!(advice_name(code)));
        }
        for value in [
            check::Overall::Ok,
            check::Overall::Degraded,
            check::Overall::Failed,
        ] {
            assert_eq!(json!(overall(value)), json!(overall_name(value)));
        }
        for value in [
            Transport::Auto,
            Transport::Udp,
            Transport::Tcp,
            Transport::Tls,
        ] {
            assert_eq!(json!(value), json!(transport_name(value)));
        }
    }

    #[test]
    fn a_check_request_takes_only_the_fields_that_matter() {
        let body = json!({
            "domain": " PBX.example ",
            "port": 5070,
            "transport": "auto",
            "srtp": "required",
            "allow_self_signed": false,
            "ca_pins": [],
        });
        let parsed = parse_request(body.as_object().unwrap().clone()).unwrap();
        assert_eq!(parsed.domain, "PBX.example");
        let request = to_check(&parsed);
        assert_eq!(request.port, NonZeroU16::new(5070));
        assert_eq!(request.transport.effective(), check::ProbeTransport::Tls);
        for (field, value) in [
            ("domain", json!("pbx.example/x")),
            ("port", json!(0)),
            ("port", json!(65536)),
            ("transport", json!("sctp")),
            ("registrar", json!("sip.example")),
        ] {
            let mut wrong = body.clone();
            wrong[field] = value;
            let refused = parse_request(wrong.as_object().unwrap().clone()).unwrap_err();
            assert_eq!(refused.field_errors()[0].field, field, "{field}");
        }
    }
}
