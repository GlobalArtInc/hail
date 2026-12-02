use schemars::schema_for;
use utoipa::OpenApi;
use utoipa::openapi::Components;

use crate::Secret;
use crate::auth::{
    AuthorizationCode, ChallengeField, ChallengeOption, ChallengeRequest, ChallengeResponse,
    ChallengeStep, FieldKind, GrantType, OAuthError, OAuthErrorCode, TokenRequest, TokenResponse,
};
use crate::capabilities::Capability;
use crate::credentials::CredentialsResponse;
use crate::device::{Device, DeviceRegistration, DeviceStatus, Platform, PushRegistration};
use crate::discovery::{AuthMethod, Branding, DiscoveryDocument, Endpoints, Flow, MethodType};
use crate::events::{EventEnvelope, EventType, EventsQuery};
use crate::profile::{
    Account, CodecList, CodecPolicy, CredentialMode, DialPlanRule, DirectorySettings, Dtmf,
    ManualAccounts, Nat, NatMode, Organisation, Policy, PortRange, PortRanges, Profile,
    PushSettings, Recording, SipServer, Srtp, Transport, UpdateSettings, VoicemailSettings,
};

pub const OPENAPI_FILE: &str = "openapi-components.json";

#[derive(OpenApi)]
#[openapi(components(schemas(
    Secret,
    DiscoveryDocument,
    AuthMethod,
    Endpoints,
    Branding,
    Flow,
    MethodType,
    ChallengeRequest,
    ChallengeOption,
    ChallengeField,
    ChallengeStep,
    AuthorizationCode,
    ChallengeResponse,
    TokenRequest,
    TokenResponse,
    OAuthError,
    OAuthErrorCode,
    FieldKind,
    GrantType,
    Capability,
    Profile,
    Organisation,
    DirectorySettings,
    VoicemailSettings,
    UpdateSettings,
    PushSettings,
    Policy,
    CodecPolicy,
    CodecList,
    ManualAccounts,
    Recording,
    Account,
    CredentialMode,
    SipServer,
    Transport,
    Srtp,
    Dtmf,
    Nat,
    NatMode,
    PortRange,
    PortRanges,
    DialPlanRule,
    CredentialsResponse,
    DeviceRegistration,
    PushRegistration,
    Device,
    DeviceStatus,
    Platform,
    EventEnvelope,
    EventType,
    EventsQuery,
)))]
struct ApiComponents;

pub fn openapi_components() -> Components {
    ApiComponents::openapi().components.unwrap_or_default()
}

fn pretty<T: serde::Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("schema serialises to JSON");
    text.push('\n');
    text
}

pub fn generated_files() -> Vec<(String, String)> {
    let named = [
        (
            "discovery-document",
            pretty(&schema_for!(DiscoveryDocument)),
        ),
        ("challenge-request", pretty(&schema_for!(ChallengeRequest))),
        (
            "challenge-response",
            pretty(&schema_for!(ChallengeResponse)),
        ),
        ("token-request", pretty(&schema_for!(TokenRequest))),
        ("token-response", pretty(&schema_for!(TokenResponse))),
        ("oauth-error", pretty(&schema_for!(OAuthError))),
        ("profile", pretty(&schema_for!(Profile))),
        (
            "credentials-response",
            pretty(&schema_for!(CredentialsResponse)),
        ),
        (
            "device-registration",
            pretty(&schema_for!(DeviceRegistration)),
        ),
        ("device", pretty(&schema_for!(Device))),
        ("event-envelope", pretty(&schema_for!(EventEnvelope))),
        ("events-query", pretty(&schema_for!(EventsQuery))),
    ];
    let mut files: Vec<(String, String)> = named
        .into_iter()
        .map(|(name, text)| (format!("{name}.json"), text))
        .collect();
    files.push((OPENAPI_FILE.to_owned(), pretty(&openapi_components())));
    files
}
