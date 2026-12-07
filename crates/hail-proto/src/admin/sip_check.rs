use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::keys::CaPin;
use crate::profile::{Srtp, Transport};
use crate::timestamp::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SipServerCheckRequest {
    pub domain: String,
    #[schema(required = true, minimum = 1, maximum = 65535)]
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: Srtp,
    pub allow_self_signed: bool,
    pub ca_pins: Vec<CaPin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipCheckTransport {
    Udp,
    Tcp,
    Tls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipCheckResolutionMethod {
    ExplicitPort,
    Srv,
    Address,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipCheckResolutionError {
    NotFound,
    Timeout,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipCheckResolution {
    pub method: SipCheckResolutionMethod,
    #[schema(required = true)]
    pub error: Option<SipCheckResolutionError>,
    pub naptr: Vec<SipCheckTransport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipProbeOutcome {
    Answered,
    Timeout,
    Refused,
    Unreachable,
    TlsFailed,
    BlockedByGuard,
    InvalidResponse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipProbeClass {
    Alive,
    Challenge,
    OpenRegistrar,
    Forbidden,
    UnknownUser,
    ServerError,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipProbe {
    pub outcome: SipProbeOutcome,
    #[schema(required = true, minimum = 100, maximum = 699)]
    pub status: Option<u16>,
    #[schema(required = true)]
    pub class: Option<SipProbeClass>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipTlsVerdict {
    Valid,
    NameMismatch,
    Expired,
    NotYetValid,
    UntrustedIssuer,
    SelfSigned,
    PinMismatch,
    HandshakeFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipCheckTls {
    pub verdict: SipTlsVerdict,
    pub accepted_by_policy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipCheckTarget {
    pub transport: SipCheckTransport,
    pub host: String,
    pub address: String,
    #[schema(minimum = 1, maximum = 65535)]
    pub port: u16,
    pub options: SipProbe,
    pub register: SipProbe,
    #[schema(required = true)]
    pub tls: Option<SipCheckTls>,
    #[schema(required = true)]
    pub round_trip_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipCheckAdviceCode {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipCheckAdvice {
    pub code: SipCheckAdviceCode,
    pub transports: Vec<SipCheckTransport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SipCheckOverall {
    Ok,
    Degraded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipServerCheck {
    pub checked_at: Timestamp,
    pub domain: String,
    pub effective_transport: SipCheckTransport,
    pub srtp: Srtp,
    pub resolution: SipCheckResolution,
    pub targets: Vec<SipCheckTarget>,
    pub advice: Vec<SipCheckAdvice>,
    pub overall: SipCheckOverall,
}
