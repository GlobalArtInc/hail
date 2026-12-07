use std::net::IpAddr;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use rustls::RootCertStore;

pub const MAX_RESPONSE_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProbeTransport {
    Udp,
    Tcp,
    Tls,
}

impl ProbeTransport {
    pub const ALL: [ProbeTransport; 3] = [
        ProbeTransport::Udp,
        ProbeTransport::Tcp,
        ProbeTransport::Tls,
    ];

    pub fn default_port(self) -> u16 {
        match self {
            ProbeTransport::Udp | ProbeTransport::Tcp => 5060,
            ProbeTransport::Tls => 5061,
        }
    }

    pub(crate) fn via_token(self) -> &'static str {
        match self {
            ProbeTransport::Udp => "UDP",
            ProbeTransport::Tcp => "TCP",
            ProbeTransport::Tls => "TLS",
        }
    }

    pub(crate) fn uri_parameter(self) -> &'static str {
        match self {
            ProbeTransport::Udp => "udp",
            ProbeTransport::Tcp => "tcp",
            ProbeTransport::Tls => "tls",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Auto,
    Udp,
    Tcp,
    Tls,
}

impl Transport {
    pub fn effective(self) -> ProbeTransport {
        match self {
            Transport::Udp => ProbeTransport::Udp,
            Transport::Tcp => ProbeTransport::Tcp,
            Transport::Auto | Transport::Tls => ProbeTransport::Tls,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Srtp {
    Off,
    Optional,
    Required,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRequest {
    pub domain: String,
    pub port: Option<NonZeroU16>,
    pub transport: Transport,
    pub srtp: Srtp,
    pub allow_self_signed: bool,
    pub ca_pins: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub total: Duration,
    pub resolution: Duration,
    pub udp_wait: Duration,
    pub udp_retransmits: [Duration; 2],
    pub tcp_connect: Duration,
    pub tls_connect: Duration,
    pub response: Duration,
    pub max_targets: usize,
    pub max_addresses: usize,
    pub concurrency: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            total: Duration::from_secs(15),
            resolution: Duration::from_secs(5),
            udp_wait: Duration::from_secs(3),
            udp_retransmits: [Duration::from_millis(500), Duration::from_secs(1)],
            tcp_connect: Duration::from_secs(3),
            tls_connect: Duration::from_secs(4),
            response: Duration::from_secs(3),
            max_targets: 8,
            max_addresses: 4,
            concurrency: 8,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub allow_private: bool,
    pub roots: Arc<RootCertStore>,
    pub limits: Limits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionMethod {
    ExplicitPort,
    Srv,
    Address,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionError {
    NotFound,
    Timeout,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub method: ResolutionMethod,
    pub error: Option<ResolutionError>,
    pub naptr: Vec<ProbeTransport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Answered,
    Timeout,
    Refused,
    Unreachable,
    TlsFailed,
    BlockedByGuard,
    InvalidResponse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Alive,
    Challenge,
    OpenRegistrar,
    Forbidden,
    UnknownUser,
    ServerError,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probe {
    pub outcome: Outcome,
    pub status: Option<u16>,
    pub class: Option<Class>,
}

impl Probe {
    pub fn failed(outcome: Outcome) -> Probe {
        Probe {
            outcome,
            status: None,
            class: None,
        }
    }

    pub fn answered(&self) -> bool {
        self.outcome == Outcome::Answered
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsVerdict {
    Valid,
    NameMismatch,
    Expired,
    NotYetValid,
    UntrustedIssuer,
    SelfSigned,
    PinMismatch,
    HandshakeFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlsResult {
    pub verdict: TlsVerdict,
    pub accepted_by_policy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetReport {
    pub transport: ProbeTransport,
    pub host: String,
    pub address: IpAddr,
    pub port: u16,
    pub options: Probe,
    pub register: Probe,
    pub tls: Option<TlsResult>,
    pub round_trip_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdviceCode {
    DnsFailure,
    GuardBlocked,
    NoTargetAnswers,
    EffectiveTransportRejected,
    EffectiveTransportUnreachable,
    SrtpRequiresTls,
    TlsNameMismatch,
    TlsUntrustedIssuer,
    TlsCertificateExpired,
    OpenRegistrar,
    AllOk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    pub code: AdviceCode,
    pub transports: Vec<ProbeTransport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overall {
    Ok,
    Degraded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub domain: String,
    pub effective_transport: ProbeTransport,
    pub srtp: Srtp,
    pub resolution: Resolution,
    pub targets: Vec<TargetReport>,
    pub advice: Vec<Advice>,
    pub overall: Overall,
}
