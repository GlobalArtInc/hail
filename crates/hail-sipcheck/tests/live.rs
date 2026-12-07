use std::num::NonZeroU16;
use std::sync::Arc;

use hail_sipcheck::{
    CheckRequest, Limits, Settings, Srtp, SystemResolver, Transport, check, native_roots,
};

fn transport(text: &str) -> Transport {
    match text {
        "udp" => Transport::Udp,
        "tcp" => Transport::Tcp,
        "tls" => Transport::Tls,
        _ => Transport::Auto,
    }
}

#[tokio::test]
#[ignore = "reaches a real PBX: HAIL_SIPCHECK_DOMAIN=sip.kompaas.tech [HAIL_SIPCHECK_TRANSPORT=auto] [HAIL_SIPCHECK_PORT=5060] cargo test -p hail-sipcheck --test live -- --ignored --nocapture"]
async fn a_real_pbx_is_checked_through_the_system_resolver() {
    let domain = std::env::var("HAIL_SIPCHECK_DOMAIN").expect("HAIL_SIPCHECK_DOMAIN names the PBX");
    let request = CheckRequest {
        domain,
        port: std::env::var("HAIL_SIPCHECK_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .and_then(NonZeroU16::new),
        transport: transport(&std::env::var("HAIL_SIPCHECK_TRANSPORT").unwrap_or_default()),
        srtp: Srtp::Required,
        allow_self_signed: false,
        ca_pins: Vec::new(),
    };
    let resolver = SystemResolver::from_system();
    assert!(resolver.is_available());
    let settings = Settings {
        allow_private: false,
        roots: Arc::new(native_roots()),
        limits: Limits::default(),
    };
    let report = check(&request, &resolver, &settings).await.unwrap();
    println!("{report:#?}");
    assert_eq!(report.resolution.error, None);
    assert!(!report.targets.is_empty());
}
