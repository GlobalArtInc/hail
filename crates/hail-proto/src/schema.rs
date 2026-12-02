use schemars::schema_for;
use serde_json::{Map, Value};
use utoipa::OpenApi;
use utoipa::openapi::Components;

use crate::Secret;
use crate::Timestamp;
use crate::auth::{
    AuthorizationCode, AuthorizeQuery, ChallengeField, ChallengeOption, ChallengeRequest,
    ChallengeResponse, ChallengeStep, ClientId, CodeChallengeMethod, FieldKind, OAuthError,
    OAuthErrorCode, ResponseType, RevokeRequest, StepError, TokenRequest, TokenResponse, TokenType,
    TokenTypeHint,
};
use crate::capabilities::Capability;
use crate::credentials::CredentialsResponse;
use crate::device::{Device, DeviceStatus, DeviceUpdate, HpkeSuite, Platform, PushRegistration};
use crate::discovery::{AuthMethod, Branding, DiscoveryDocument, Endpoints, Flow, MethodType};
use crate::events::{EventEnvelope, EventType, EventsQuery};
use crate::keys::{CaPin, HpkePublicKey};
use crate::problem::Problem;
use crate::profile::{
    Account, Codec, CodecList, CodecPolicy, CredentialMode, DialPlanRule, DirectorySettings, Dtmf,
    Edge, ManualAccounts, Nat, NatMode, Organisation, Policy, PortRange, PortRanges, Profile,
    PushSettings, Recording, SipServer, Srtp, Transport, UpdateSettings, VoicemailSettings,
};

pub const OPENAPI_COMPONENTS_FILE: &str = "openapi-components.json";
pub const OPENAPI_FILE: &str = "openapi.json";

#[derive(OpenApi)]
#[openapi(
    info(title = "Hail API", version = "1.0.0"),
    paths(
        crate::operations::discovery,
        crate::operations::authorize,
        crate::operations::challenge,
        crate::operations::token,
        crate::operations::revoke,
        crate::operations::profile,
        crate::operations::credentials,
        crate::operations::device,
        crate::operations::update_device,
        crate::operations::events,
    ),
    components(schemas(
        Secret,
        Timestamp,
        HpkePublicKey,
        CaPin,
        DiscoveryDocument,
        AuthMethod,
        Endpoints,
        Branding,
        Flow,
        MethodType,
        ClientId,
        ResponseType,
        CodeChallengeMethod,
        ChallengeRequest,
        AuthorizeQuery,
        ChallengeOption,
        ChallengeField,
        StepError,
        ChallengeStep,
        AuthorizationCode,
        ChallengeResponse,
        TokenRequest,
        TokenResponse,
        TokenType,
        TokenTypeHint,
        RevokeRequest,
        OAuthError,
        OAuthErrorCode,
        FieldKind,
        Problem,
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
        Codec,
        ManualAccounts,
        Recording,
        Account,
        Edge,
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
        DeviceUpdate,
        PushRegistration,
        HpkeSuite,
        Device,
        DeviceStatus,
        Platform,
        EventEnvelope,
        EventType,
        EventsQuery,
    ))
)]
struct ApiDocument;

pub fn openapi_components() -> Components {
    ApiDocument::openapi().components.unwrap_or_default()
}

pub fn openapi_document() -> utoipa::openapi::OpenApi {
    ApiDocument::openapi()
}

pub fn canonicalize(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut ordered = Map::new();
            for (key, child) in entries {
                ordered.insert(key, canonicalize(child));
            }
            Value::Object(ordered)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonicalize).collect()),
        other => other,
    }
}

fn pretty<T: serde::Serialize>(value: &T) -> String {
    let tree = serde_json::to_value(value).expect("schema converts to a JSON value");
    let mut text =
        serde_json::to_string_pretty(&canonicalize(tree)).expect("schema serialises to JSON");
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
        ("authorize-query", pretty(&schema_for!(AuthorizeQuery))),
        (
            "challenge-response",
            pretty(&schema_for!(ChallengeResponse)),
        ),
        ("token-request", pretty(&schema_for!(TokenRequest))),
        ("token-response", pretty(&schema_for!(TokenResponse))),
        ("revoke-request", pretty(&schema_for!(RevokeRequest))),
        ("oauth-error", pretty(&schema_for!(OAuthError))),
        ("problem", pretty(&schema_for!(Problem))),
        ("profile", pretty(&schema_for!(Profile))),
        (
            "credentials-response",
            pretty(&schema_for!(CredentialsResponse)),
        ),
        ("device", pretty(&schema_for!(Device))),
        ("device-update", pretty(&schema_for!(DeviceUpdate))),
        ("event-envelope", pretty(&schema_for!(EventEnvelope))),
        ("events-query", pretty(&schema_for!(EventsQuery))),
    ];
    let mut files: Vec<(String, String)> = named
        .into_iter()
        .map(|(name, text)| (format!("{name}.json"), text))
        .collect();
    files.push((
        OPENAPI_COMPONENTS_FILE.to_owned(),
        pretty(&openapi_components()),
    ));
    files.push((OPENAPI_FILE.to_owned(), pretty(&openapi_document())));
    files
}
