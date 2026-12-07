mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use hail_sipcheck::{
    AdviceCode, CheckError, Outcome, Overall, ProbeTransport, ResolutionError, ResolutionMethod,
    Transport, check,
};
use support::resolver::{FakeResolver, Trouble};
use support::stand::{Behaviour, REGISTRAR, Stand};
use support::{DOMAIN, limits, no_roots, on, request, settings};

#[tokio::test]
async fn a_failing_or_silent_resolver_is_a_dns_failure_within_its_limit() {
    for (trouble, error) in [
        (Trouble::Fail, ResolutionError::Failed),
        (Trouble::Hang, ResolutionError::Timeout),
    ] {
        let started = Instant::now();
        let report = check(
            &request(Transport::Auto, None),
            &FakeResolver::troubled(trouble),
            &settings(false, no_roots()),
        )
        .await
        .unwrap();
        assert!(started.elapsed() < limits().resolution + Duration::from_secs(1));
        assert_eq!(report.resolution.error, Some(error), "{trouble:?}");
        assert!(report.targets.is_empty());
        assert_eq!(report.advice[0].code, AdviceCode::DnsFailure);
        assert_eq!(report.overall, Overall::Failed);
    }
    let unknown = check(
        &request(Transport::Udp, Some(5060)),
        &FakeResolver::new(),
        &settings(false, no_roots()),
    )
    .await
    .unwrap();
    assert_eq!(unknown.resolution.error, Some(ResolutionError::NotFound));
}

#[tokio::test]
async fn srv_targets_and_their_addresses_are_capped() {
    let mut resolver = FakeResolver::new();
    for (service, port) in [
        ("_sip._udp", 5060),
        ("_sip._tcp", 5070),
        ("_sips._tcp", 5061),
    ] {
        let hosts: Vec<String> = (0..10)
            .map(|index| format!("h{index}.{service}.test").replace('_', ""))
            .collect();
        let records: Vec<(u16, u16, &str)> =
            hosts.iter().map(|host| (10, port, host.as_str())).collect();
        resolver = resolver.srv(&format!("{service}.{DOMAIN}"), &records);
        for host in &hosts {
            let addresses = [
                "127.0.0.1",
                "127.0.0.2",
                "127.0.0.3",
                "127.0.0.4",
                "127.0.0.5",
                "::1",
            ];
            resolver = resolver.host(host, &[&addresses]);
        }
    }
    let report = check(
        &request(Transport::Auto, None),
        &resolver,
        &settings(false, no_roots()),
    )
    .await
    .unwrap();
    assert_eq!(report.resolution.method, ResolutionMethod::Srv);
    let mut per_target: BTreeMap<(ProbeTransport, String, u16), BTreeSet<IpAddr>> = BTreeMap::new();
    for target in &report.targets {
        assert_eq!(target.options.outcome, Outcome::BlockedByGuard);
        per_target
            .entry((target.transport, target.host.clone(), target.port))
            .or_default()
            .insert(target.address);
    }
    assert_eq!(per_target.len(), 8);
    assert!(per_target.values().all(|addresses| addresses.len() == 4));
    for transport in ProbeTransport::ALL {
        assert!(per_target.keys().any(|(found, _, _)| *found == transport));
    }
    assert!(
        report
            .advice
            .iter()
            .any(|advice| advice.code == AdviceCode::GuardBlocked)
    );
}

#[tokio::test]
async fn the_guard_refuses_private_targets_without_connecting() {
    let stand = Stand::start(Behaviour::every(REGISTRAR), None).await;
    let resolver = FakeResolver::new().host(DOMAIN, &[&["127.0.0.1", "::ffff:169.254.169.254"]]);
    let report = check(
        &request(Transport::Udp, Some(stand.port)),
        &resolver,
        &settings(false, no_roots()),
    )
    .await
    .unwrap();
    assert_eq!(report.targets.len(), 6);
    for target in &report.targets {
        assert_eq!(
            target.options.outcome,
            Outcome::BlockedByGuard,
            "{target:?}"
        );
        assert_eq!(target.register.outcome, Outcome::BlockedByGuard);
    }
    let mut literal = request(Transport::Udp, Some(stand.port));
    literal.domain = "127.0.0.1".to_owned();
    let direct = check(&literal, &FakeResolver::new(), &settings(false, no_roots()))
        .await
        .unwrap();
    assert!(
        direct
            .targets
            .iter()
            .all(|target| target.options.outcome == Outcome::BlockedByGuard)
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(stand.seen.hits(), 0);
    assert_eq!(report.overall, Overall::Failed);
    assert_eq!(report.advice[0].code, AdviceCode::GuardBlocked);
}

#[tokio::test]
async fn probes_use_the_address_resolved_once() {
    let stand = Stand::start(Behaviour::every(REGISTRAR), None).await;
    let resolver = FakeResolver::new().host(DOMAIN, &[&["127.0.0.1"], &["::1"]]);
    let report = check(
        &request(Transport::Udp, Some(stand.port)),
        &resolver,
        &settings(true, no_roots()),
    )
    .await
    .unwrap();
    assert_eq!(resolver.address_lookups(DOMAIN), 1);
    assert!(
        report
            .targets
            .iter()
            .all(|target| target.address.to_string() == "127.0.0.1")
    );
    assert_eq!(on(&report, ProbeTransport::Udp).register.status, Some(401));
    assert_eq!(on(&report, ProbeTransport::Tcp).register.status, Some(401));
}

#[tokio::test]
async fn a_domain_that_is_not_a_host_name_is_refused() {
    let mut asked = request(Transport::Udp, Some(5060));
    asked.domain = "pbx.example\r\nVia: x".to_owned();
    let refused = check(&asked, &FakeResolver::new(), &settings(true, no_roots())).await;
    assert_eq!(refused, Err(CheckError::InvalidDomain));
}
