use crate::model::{
    Advice, AdviceCode, Class, Outcome, Overall, ProbeTransport, Resolution, Srtp, TargetReport,
    TlsVerdict,
};

fn works(target: &TargetReport) -> bool {
    matches!(
        target.register.class,
        Some(Class::Challenge | Class::OpenRegistrar)
    ) && target.tls.is_none_or(|tls| tls.accepted_by_policy)
}

fn answered(target: &TargetReport) -> bool {
    target.options.answered() || target.register.answered()
}

fn blocked(target: &TargetReport) -> bool {
    target.options.outcome == Outcome::BlockedByGuard
}

fn of(targets: &[TargetReport], transport: ProbeTransport) -> impl Iterator<Item = &TargetReport> {
    targets
        .iter()
        .filter(move |target| target.transport == transport)
}

fn tls_code(verdict: TlsVerdict) -> Option<AdviceCode> {
    match verdict {
        TlsVerdict::NameMismatch => Some(AdviceCode::TlsNameMismatch),
        TlsVerdict::Expired | TlsVerdict::NotYetValid => Some(AdviceCode::TlsCertificateExpired),
        TlsVerdict::UntrustedIssuer | TlsVerdict::SelfSigned | TlsVerdict::PinMismatch => {
            Some(AdviceCode::TlsUntrustedIssuer)
        }
        TlsVerdict::Valid | TlsVerdict::HandshakeFailed => None,
    }
}

fn advise(advice: &mut Vec<Advice>, code: AdviceCode, transports: Vec<ProbeTransport>) {
    if !advice.iter().any(|item| item.code == code) {
        advice.push(Advice { code, transports });
    }
}

pub(crate) fn assess(
    effective: ProbeTransport,
    srtp: Srtp,
    resolution: &Resolution,
    targets: &[TargetReport],
) -> (Vec<Advice>, Overall) {
    let mut advice = Vec::new();
    if resolution.error.is_some() || targets.is_empty() {
        advise(&mut advice, AdviceCode::DnsFailure, Vec::new());
        return (advice, Overall::Failed);
    }
    let mut failed = false;
    let mut warned = false;
    if targets.iter().any(blocked) {
        advise(&mut advice, AdviceCode::GuardBlocked, Vec::new());
        warned = true;
    }
    let nothing_answered = !targets.iter().any(answered);
    if nothing_answered && !targets.iter().all(blocked) {
        advise(&mut advice, AdviceCode::NoTargetAnswers, Vec::new());
    }
    let effective_works = of(targets, effective).any(works);
    if !effective_works {
        failed = true;
        let alternatives: Vec<ProbeTransport> = ProbeTransport::ALL
            .into_iter()
            .filter(|transport| *transport != effective && of(targets, *transport).any(works))
            .collect();
        let effective_answers = of(targets, effective).any(answered);
        if !nothing_answered {
            if alternatives.is_empty() && !effective_answers {
                advise(
                    &mut advice,
                    AdviceCode::EffectiveTransportUnreachable,
                    Vec::new(),
                );
            } else {
                advise(
                    &mut advice,
                    AdviceCode::EffectiveTransportRejected,
                    alternatives,
                );
            }
        }
    }
    if srtp != Srtp::Off && effective != ProbeTransport::Tls {
        advise(&mut advice, AdviceCode::SrtpRequiresTls, Vec::new());
        failed = true;
    }
    for verdict in targets
        .iter()
        .filter_map(|target| target.tls.map(|tls| tls.verdict))
    {
        if let Some(code) = tls_code(verdict) {
            advise(&mut advice, code, Vec::new());
            warned = true;
        }
    }
    if targets
        .iter()
        .any(|target| target.register.class == Some(Class::OpenRegistrar))
    {
        advise(&mut advice, AdviceCode::OpenRegistrar, Vec::new());
        warned = true;
    }
    let other_silent = ProbeTransport::ALL
        .into_iter()
        .filter(|transport| *transport != effective)
        .any(|transport| {
            let mut listed = of(targets, transport).peekable();
            listed.peek().is_some() && !listed.any(answered)
        });
    if other_silent {
        warned = true;
    }
    advice.sort_by_key(|item| item.code);
    let overall = if failed {
        Overall::Failed
    } else if warned {
        Overall::Degraded
    } else {
        advise(&mut advice, AdviceCode::AllOk, Vec::new());
        Overall::Ok
    };
    (advice, overall)
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;
    use crate::model::{Probe, ResolutionMethod, TlsResult};

    fn probe(status: u16, class: Class) -> Probe {
        Probe {
            outcome: Outcome::Answered,
            status: Some(status),
            class: Some(class),
        }
    }

    fn target(transport: ProbeTransport, register: Probe) -> TargetReport {
        TargetReport {
            transport,
            host: "pbx.example".to_owned(),
            address: IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)),
            port: transport.default_port(),
            options: probe(200, Class::Alive),
            register,
            tls: (transport == ProbeTransport::Tls).then_some(TlsResult {
                verdict: TlsVerdict::Valid,
                accepted_by_policy: true,
            }),
            round_trip_ms: Some(5),
        }
    }

    fn resolution() -> Resolution {
        Resolution {
            method: ResolutionMethod::Srv,
            error: None,
            naptr: Vec::new(),
        }
    }

    fn codes(advice: &[Advice]) -> Vec<AdviceCode> {
        advice.iter().map(|item| item.code).collect()
    }

    #[test]
    fn a_forbidden_client_transport_names_the_one_that_challenges() {
        let targets = [
            target(ProbeTransport::Udp, probe(401, Class::Challenge)),
            target(ProbeTransport::Tcp, Probe::failed(Outcome::Refused)),
            target(ProbeTransport::Tls, probe(403, Class::Forbidden)),
        ];
        let (advice, overall) =
            assess(ProbeTransport::Tls, Srtp::Required, &resolution(), &targets);
        assert_eq!(overall, Overall::Failed);
        assert_eq!(
            advice,
            vec![Advice {
                code: AdviceCode::EffectiveTransportRejected,
                transports: vec![ProbeTransport::Udp],
            }]
        );
    }

    #[test]
    fn warnings_degrade_and_srtp_without_tls_fails() {
        let all =
            |register: Probe| ProbeTransport::ALL.map(|transport| target(transport, register));
        let (advice, overall) = assess(
            ProbeTransport::Udp,
            Srtp::Off,
            &resolution(),
            &all(probe(401, Class::Challenge)),
        );
        assert_eq!(
            (codes(&advice), overall),
            (vec![AdviceCode::AllOk], Overall::Ok)
        );
        let (advice, overall) = assess(
            ProbeTransport::Udp,
            Srtp::Off,
            &resolution(),
            &all(probe(200, Class::OpenRegistrar)),
        );
        assert_eq!(
            (codes(&advice), overall),
            (vec![AdviceCode::OpenRegistrar], Overall::Degraded)
        );
        let (advice, overall) = assess(
            ProbeTransport::Udp,
            Srtp::Optional,
            &resolution(),
            &all(probe(401, Class::Challenge)),
        );
        assert_eq!(
            (codes(&advice), overall),
            (vec![AdviceCode::SrtpRequiresTls], Overall::Failed)
        );
        let mut silent = all(probe(401, Class::Challenge));
        silent[1].options = Probe::failed(Outcome::Timeout);
        silent[1].register = Probe::failed(Outcome::Timeout);
        let (advice, overall) = assess(ProbeTransport::Udp, Srtp::Off, &resolution(), &silent);
        assert_eq!((codes(&advice), overall), (Vec::new(), Overall::Degraded));
    }

    #[test]
    fn a_certificate_accepted_only_by_policy_is_a_warning() {
        let mut targets =
            ProbeTransport::ALL.map(|transport| target(transport, probe(401, Class::Challenge)));
        targets[2].tls = Some(TlsResult {
            verdict: TlsVerdict::SelfSigned,
            accepted_by_policy: true,
        });
        let (advice, overall) =
            assess(ProbeTransport::Tls, Srtp::Required, &resolution(), &targets);
        assert_eq!(
            (codes(&advice), overall),
            (vec![AdviceCode::TlsUntrustedIssuer], Overall::Degraded)
        );
        targets[2].tls = Some(TlsResult {
            verdict: TlsVerdict::NameMismatch,
            accepted_by_policy: false,
        });
        let (advice, overall) =
            assess(ProbeTransport::Tls, Srtp::Required, &resolution(), &targets);
        assert_eq!(overall, Overall::Failed);
        assert_eq!(
            codes(&advice),
            vec![
                AdviceCode::EffectiveTransportRejected,
                AdviceCode::TlsNameMismatch
            ]
        );
    }
}
