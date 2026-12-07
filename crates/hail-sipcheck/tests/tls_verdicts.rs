mod support;

use std::sync::Arc;

use hail_sipcheck::{
    AdviceCode, CheckRequest, Overall, ProbeTransport, Report, RootCertStore, TlsResult,
    TlsVerdict, Transport, check,
};
use support::certs::{Authority, Identity, Validity, self_signed};
use support::resolver::FakeResolver;
use support::stand::{Behaviour, REGISTRAR, Stand};
use support::{DOMAIN, no_roots, on, request, settings};

async fn checked(
    identity: &Identity,
    roots: Arc<RootCertStore>,
    tune: impl Fn(&mut CheckRequest),
) -> Report {
    let stand = Stand::start(Behaviour::every(REGISTRAR), Some(identity)).await;
    let resolver = FakeResolver::new().host(DOMAIN, &[&["127.0.0.1"]]);
    let mut asked = request(Transport::Tls, Some(stand.port));
    tune(&mut asked);
    check(&asked, &resolver, &settings(true, roots))
        .await
        .unwrap()
}

fn tls(report: &Report) -> TlsResult {
    on(report, ProbeTransport::Tls).tls.unwrap()
}

fn has(report: &Report, code: AdviceCode) -> bool {
    report.advice.iter().any(|advice| advice.code == code)
}

#[tokio::test]
async fn a_certificate_for_another_name_is_a_name_mismatch() {
    let authority = Authority::new("Hail check CA");
    let identity = authority.issue(&["other.check.test"], Validity::Current);
    let report = checked(&identity, authority.roots(), |_| {}).await;
    assert_eq!(
        tls(&report),
        TlsResult {
            verdict: TlsVerdict::NameMismatch,
            accepted_by_policy: false
        }
    );
    assert_eq!(on(&report, ProbeTransport::Tls).register.status, Some(401));
    assert!(has(&report, AdviceCode::TlsNameMismatch));
    assert!(has(&report, AdviceCode::EffectiveTransportRejected));
    assert_eq!(report.overall, Overall::Failed);
}

#[tokio::test]
async fn expired_and_future_certificates_have_their_own_verdicts() {
    let authority = Authority::new("Hail check CA");
    for (validity, verdict) in [
        (Validity::Expired, TlsVerdict::Expired),
        (Validity::NotYetValid, TlsVerdict::NotYetValid),
    ] {
        let identity = authority.issue(&[DOMAIN], validity);
        let report = checked(&identity, authority.roots(), |_| {}).await;
        assert_eq!(tls(&report).verdict, verdict);
        assert!(!tls(&report).accepted_by_policy);
        assert!(has(&report, AdviceCode::TlsCertificateExpired));
    }
}

#[tokio::test]
async fn a_self_signed_certificate_is_accepted_only_when_allowed() {
    let identity = self_signed(&[DOMAIN]);
    let refused = checked(&identity, no_roots(), |_| {}).await;
    assert_eq!(
        tls(&refused),
        TlsResult {
            verdict: TlsVerdict::SelfSigned,
            accepted_by_policy: false
        }
    );
    assert_eq!(refused.overall, Overall::Failed);
    let allowed = checked(&identity, no_roots(), |asked| {
        asked.allow_self_signed = true
    })
    .await;
    assert_eq!(
        tls(&allowed),
        TlsResult {
            verdict: TlsVerdict::SelfSigned,
            accepted_by_policy: true
        }
    );
    assert_eq!(allowed.overall, Overall::Degraded);
    assert!(has(&allowed, AdviceCode::TlsUntrustedIssuer));
    let renamed = self_signed(&["other.check.test"]);
    let mismatch = checked(&renamed, no_roots(), |asked| asked.allow_self_signed = true).await;
    assert_eq!(tls(&mismatch).verdict, TlsVerdict::NameMismatch);
    assert!(!tls(&mismatch).accepted_by_policy);
}

#[tokio::test]
async fn ca_pins_replace_the_trust_store() {
    let identity = self_signed(&[DOMAIN]);
    let pinned = checked(&identity, no_roots(), |asked| {
        asked.ca_pins = vec![identity.pin()]
    })
    .await;
    assert_eq!(
        tls(&pinned),
        TlsResult {
            verdict: TlsVerdict::Valid,
            accepted_by_policy: true
        }
    );
    assert_eq!(pinned.overall, Overall::Ok);
    let wrong = checked(&identity, no_roots(), |asked| {
        asked.ca_pins = vec![[7; 32]];
        asked.allow_self_signed = true;
    })
    .await;
    assert_eq!(
        tls(&wrong),
        TlsResult {
            verdict: TlsVerdict::PinMismatch,
            accepted_by_policy: false
        }
    );
    let authority = Authority::new("Hail check CA");
    let issued = authority.issue(&[DOMAIN], Validity::Current);
    let leaf = checked(&issued, no_roots(), |asked| {
        asked.ca_pins = vec![issued.pin()]
    })
    .await;
    assert_eq!(tls(&leaf).verdict, TlsVerdict::Valid);
    let untrusted = checked(&issued, no_roots(), |_| {}).await;
    assert_eq!(tls(&untrusted).verdict, TlsVerdict::UntrustedIssuer);
    let chained = authority
        .issue(&[DOMAIN], Validity::Current)
        .with_extra(authority.der.clone());
    let by_ca = checked(&chained, no_roots(), |asked| {
        asked.ca_pins = vec![authority.pin()]
    })
    .await;
    assert_eq!(tls(&by_ca).verdict, TlsVerdict::Valid);
    let forged = Authority::new("Hail check CA")
        .issue(&[DOMAIN], Validity::Current)
        .with_extra(authority.der.clone());
    let refused = checked(&forged, no_roots(), |asked| {
        asked.ca_pins = vec![authority.pin()]
    })
    .await;
    assert_eq!(tls(&refused).verdict, TlsVerdict::UntrustedIssuer);
    assert!(!tls(&refused).accepted_by_policy);
}

#[tokio::test]
async fn a_pinned_certificate_out_of_its_validity_is_not_accepted() {
    let authority = Authority::new("Hail check CA");
    for (validity, verdict) in [
        (Validity::Expired, TlsVerdict::Expired),
        (Validity::NotYetValid, TlsVerdict::NotYetValid),
    ] {
        let leaf = authority.issue(&[DOMAIN], validity);
        let leaf_pin = leaf.pin();
        let chained = authority
            .issue(&[DOMAIN], validity)
            .with_extra(authority.der.clone());
        for (identity, pin) in [(&leaf, leaf_pin), (&chained, authority.pin())] {
            let report = checked(identity, no_roots(), |asked| asked.ca_pins = vec![pin]).await;
            assert_eq!(
                tls(&report),
                TlsResult {
                    verdict,
                    accepted_by_policy: false
                },
                "{validity:?}"
            );
            assert_eq!(report.overall, Overall::Failed);
        }
    }
}
