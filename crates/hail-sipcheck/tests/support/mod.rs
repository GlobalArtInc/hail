#![allow(dead_code)]

pub mod certs;
pub mod resolver;
pub mod stand;

use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use hail_sipcheck::{
    CheckRequest, Limits, ProbeTransport, Report, RootCertStore, Settings, Srtp, TargetReport,
    Transport,
};

pub const DOMAIN: &str = "pbx.check.test";

pub fn limits() -> Limits {
    Limits {
        total: Duration::from_secs(6),
        resolution: Duration::from_secs(2),
        udp_wait: Duration::from_millis(900),
        udp_retransmits: [Duration::from_millis(100), Duration::from_millis(200)],
        tcp_connect: Duration::from_secs(1),
        tls_connect: Duration::from_secs(2),
        response: Duration::from_secs(1),
        ..Limits::default()
    }
}

pub fn settings(allow_private: bool, roots: Arc<RootCertStore>) -> Settings {
    Settings {
        allow_private,
        roots,
        limits: limits(),
    }
}

pub fn no_roots() -> Arc<RootCertStore> {
    Arc::new(RootCertStore::empty())
}

pub fn request(transport: Transport, port: Option<u16>) -> CheckRequest {
    CheckRequest {
        domain: DOMAIN.to_owned(),
        port: port.and_then(NonZeroU16::new),
        transport,
        srtp: Srtp::Off,
        allow_self_signed: false,
        ca_pins: Vec::new(),
    }
}

pub fn on(report: &Report, transport: ProbeTransport) -> &TargetReport {
    report
        .targets
        .iter()
        .find(|target| target.transport == transport)
        .unwrap_or_else(|| panic!("a {transport:?} target in {report:#?}"))
}
