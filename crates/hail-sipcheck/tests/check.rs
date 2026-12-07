mod support;

use std::time::{Duration, Instant};

use hail_sipcheck::{
    Advice, AdviceCode, Class, Outcome, Overall, ProbeTransport, ResolutionMethod, Srtp,
    TlsVerdict, Transport, USER_PREFIX, check,
};
use support::certs::Authority;
use support::resolver::FakeResolver;
use support::stand::{Behaviour, REGISTRAR, Reply, Stand, closed_port};
use support::{DOMAIN, limits, no_roots, on, request, settings};

fn loopback() -> FakeResolver {
    FakeResolver::new().host(DOMAIN, &[&["127.0.0.1"]])
}

#[tokio::test]
async fn a_reachable_registrar_on_every_transport_is_ok() {
    let authority = Authority::new("Hail check CA");
    let identity = authority.issue(&[DOMAIN], support::certs::Validity::Current);
    let stand = Stand::start(Behaviour::every(REGISTRAR), Some(&identity)).await;
    let mut asked = request(Transport::Auto, Some(stand.port));
    asked.srtp = Srtp::Required;
    let report = check(&asked, &loopback(), &settings(true, authority.roots()))
        .await
        .unwrap();
    assert_eq!(report.overall, Overall::Ok, "{report:#?}");
    assert_eq!(report.effective_transport, ProbeTransport::Tls);
    assert_eq!(report.resolution.method, ResolutionMethod::ExplicitPort);
    assert_eq!(
        report.advice,
        vec![Advice {
            code: AdviceCode::AllOk,
            transports: Vec::new()
        }]
    );
    for transport in ProbeTransport::ALL {
        let target = on(&report, transport);
        assert_eq!(target.options.status, Some(200), "{transport:?}");
        assert_eq!(target.options.class, Some(Class::Alive));
        assert_eq!(target.register.status, Some(401));
        assert_eq!(target.register.class, Some(Class::Challenge));
        assert!(target.round_trip_ms.is_some());
        assert_eq!(target.port, stand.port);
    }
    let tls = on(&report, ProbeTransport::Tls).tls.unwrap();
    assert_eq!(tls.verdict, TlsVerdict::Valid);
    assert!(tls.accepted_by_policy);
    let registers: Vec<String> = stand
        .seen
        .requests()
        .into_iter()
        .filter(|text| text.starts_with("REGISTER "))
        .collect();
    assert_eq!(registers.len(), 3);
    for register in registers {
        assert!(register.starts_with(&format!("REGISTER sip:{DOMAIN} SIP/2.0\r\n")));
        assert!(register.contains("\r\nExpires: 0\r\n"), "{register}");
        assert!(!register.contains('*'), "{register}");
        assert!(!register.to_ascii_lowercase().contains("authorization"));
        let contact = register
            .split("\r\n")
            .find(|line| line.starts_with("Contact: <sip:"))
            .unwrap();
        let user = contact
            .strip_prefix(&format!("Contact: <sip:{USER_PREFIX}"))
            .and_then(|rest| rest.split_once('@'))
            .map(|(user, _)| user)
            .unwrap();
        assert_eq!(user.len(), 8, "{contact}");
        assert!(
            user.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{contact}"
        );
    }
}

#[tokio::test]
async fn a_client_transport_that_forbids_names_the_one_that_challenges() {
    let authority = Authority::new("Hail check CA");
    let identity = authority.issue(&[DOMAIN], support::certs::Validity::Current);
    let behaviour = Behaviour {
        udp: REGISTRAR,
        tcp: Reply::Silent,
        tls: Reply::Status {
            options: 200,
            register: 403,
        },
        delay: Duration::ZERO,
    };
    let stand = Stand::start(behaviour, Some(&identity)).await;
    let closed = closed_port().await;
    let resolver = FakeResolver::new()
        .srv(
            &format!("_sip._udp.{DOMAIN}"),
            &[(10, stand.port, "udp.check.test")],
        )
        .srv(
            &format!("_sip._tcp.{DOMAIN}"),
            &[(10, closed, "tcp.check.test")],
        )
        .srv(
            &format!("_sips._tcp.{DOMAIN}"),
            &[(10, stand.port, "tls.check.test")],
        )
        .host("udp.check.test", &[&["127.0.0.1"]])
        .host("tcp.check.test", &[&["127.0.0.1"]])
        .host("tls.check.test", &[&["127.0.0.1"]]);
    let mut asked = request(Transport::Auto, None);
    asked.srtp = Srtp::Required;
    let report = check(&asked, &resolver, &settings(true, authority.roots()))
        .await
        .unwrap();
    assert_eq!(report.effective_transport, ProbeTransport::Tls);
    assert_eq!(report.resolution.method, ResolutionMethod::Srv);
    assert_eq!(report.resolution.naptr, vec![ProbeTransport::Udp]);
    assert_eq!(report.overall, Overall::Failed, "{report:#?}");
    assert_eq!(
        report.advice,
        vec![Advice {
            code: AdviceCode::EffectiveTransportRejected,
            transports: vec![ProbeTransport::Udp],
        }]
    );
    let tls = on(&report, ProbeTransport::Tls);
    assert_eq!(tls.host, "tls.check.test");
    assert_eq!(tls.register.class, Some(Class::Forbidden));
    assert_eq!(tls.tls.unwrap().verdict, TlsVerdict::Valid);
    assert_eq!(
        on(&report, ProbeTransport::Udp).register.class,
        Some(Class::Challenge)
    );
    assert_eq!(
        on(&report, ProbeTransport::Tcp).options.outcome,
        Outcome::Refused
    );
}

#[tokio::test]
async fn a_registrar_that_accepts_without_a_password_is_flagged() {
    let open = Reply::Status {
        options: 200,
        register: 200,
    };
    let stand = Stand::start(Behaviour::every(open), None).await;
    let report = check(
        &request(Transport::Udp, Some(stand.port)),
        &loopback(),
        &settings(true, no_roots()),
    )
    .await
    .unwrap();
    let udp = on(&report, ProbeTransport::Udp);
    assert_eq!(udp.register.status, Some(200));
    assert_eq!(udp.register.class, Some(Class::OpenRegistrar));
    assert_eq!(report.overall, Overall::Degraded);
    assert!(
        report
            .advice
            .iter()
            .any(|advice| advice.code == AdviceCode::OpenRegistrar)
    );
    assert_eq!(
        on(&report, ProbeTransport::Tls).options.outcome,
        Outcome::TlsFailed
    );
}

#[tokio::test]
async fn closed_and_silent_ports_end_within_their_limits() {
    let silent = Stand::start(Behaviour::every(Reply::Silent), None).await;
    let closed = closed_port().await;
    let resolver = FakeResolver::new()
        .srv(&format!("_sip._udp.{DOMAIN}"), &[(10, silent.port, DOMAIN)])
        .srv(&format!("_sip._tcp.{DOMAIN}"), &[(10, closed, DOMAIN)])
        .srv(&format!("_sips._tcp.{DOMAIN}"), &[(10, closed, DOMAIN)])
        .host(DOMAIN, &[&["127.0.0.1"]]);
    let started = Instant::now();
    let report = check(
        &request(Transport::Udp, None),
        &resolver,
        &settings(true, no_roots()),
    )
    .await
    .unwrap();
    assert!(
        started.elapsed() < limits().total,
        "{:?}",
        started.elapsed()
    );
    let udp = on(&report, ProbeTransport::Udp);
    assert_eq!(
        (udp.options.outcome, udp.register.outcome),
        (Outcome::Timeout, Outcome::Timeout)
    );
    for transport in [ProbeTransport::Tcp, ProbeTransport::Tls] {
        let target = on(&report, transport);
        assert_eq!(target.options.outcome, Outcome::Refused, "{transport:?}");
        assert_eq!(target.register.outcome, Outcome::Refused, "{transport:?}");
        assert_eq!(target.tls, None);
    }
    assert!(silent.seen.hits() >= 3);
    assert_eq!(report.overall, Overall::Failed);
    assert_eq!(report.advice[0].code, AdviceCode::NoTargetAnswers);
}

#[tokio::test]
async fn foreign_truncated_and_oversized_answers_are_invalid() {
    let authority = Authority::new("Hail check CA");
    let identity = authority.issue(&[DOMAIN], support::certs::Validity::Current);
    let behaviour = Behaviour {
        udp: Reply::ForeignCallId,
        tcp: Reply::Truncated,
        tls: Reply::Giant,
        delay: Duration::ZERO,
    };
    let stand = Stand::start(behaviour, Some(&identity)).await;
    let report = check(
        &request(Transport::Tls, Some(stand.port)),
        &loopback(),
        &settings(true, authority.roots()),
    )
    .await
    .unwrap();
    for transport in ProbeTransport::ALL {
        let target = on(&report, transport);
        assert_eq!(
            target.options.outcome,
            Outcome::InvalidResponse,
            "{transport:?}"
        );
        assert_eq!(
            target.register.outcome,
            Outcome::InvalidResponse,
            "{transport:?}"
        );
        assert_eq!(target.options.status, None);
    }
    assert_eq!(report.overall, Overall::Failed);
}

#[tokio::test]
async fn the_whole_check_stops_at_its_total_limit() {
    let authority = Authority::new("Hail check CA");
    let identity = authority.issue(&[DOMAIN], support::certs::Validity::Current);
    let stand = Stand::start(Behaviour::every(Reply::Silent), Some(&identity)).await;
    let mut bounded = settings(true, authority.roots());
    bounded.limits.total = Duration::from_millis(800);
    bounded.limits.udp_wait = Duration::from_secs(30);
    bounded.limits.response = Duration::from_secs(30);
    bounded.limits.tls_connect = Duration::from_secs(30);
    let started = Instant::now();
    let report = check(
        &request(Transport::Tls, Some(stand.port)),
        &loopback(),
        &bounded,
    )
    .await
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    for target in &report.targets {
        assert_eq!(target.options.outcome, Outcome::Timeout, "{target:?}");
    }
}

#[tokio::test]
async fn answers_gathered_before_the_total_limit_are_kept() {
    let authority = Authority::new("Hail check CA");
    let identity = authority.issue(&[DOMAIN], support::certs::Validity::Current);
    let stand = Stand::start(Behaviour::every(Reply::OptionsOnly), Some(&identity)).await;
    let mut bounded = settings(true, authority.roots());
    bounded.limits.total = Duration::from_millis(1500);
    bounded.limits.udp_wait = Duration::from_secs(30);
    bounded.limits.response = Duration::from_secs(30);
    let report = check(
        &request(Transport::Tls, Some(stand.port)),
        &loopback(),
        &bounded,
    )
    .await
    .unwrap();
    for target in &report.targets {
        assert_eq!(target.options.status, Some(200), "{target:?}");
        assert_eq!(target.register.outcome, Outcome::Timeout, "{target:?}");
    }
    assert_eq!(
        on(&report, ProbeTransport::Tls).tls.map(|tls| tls.verdict),
        Some(TlsVerdict::Valid)
    );
}
