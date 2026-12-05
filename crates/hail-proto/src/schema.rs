use schemars::schema_for;
use serde_json::{Map, Value, json};
use utoipa::openapi::extensions::ExtensionsBuilder;
use utoipa::openapi::schema::{AllOfBuilder, AnyOfBuilder, ObjectBuilder, Schema, Type};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::openapi::{Components, Ref, RefOr};
use utoipa::{Modify, OpenApi};

use crate::Secret;
use crate::Timestamp;
use crate::admin_sip::{
    AdminNat, AdminNatMode, AdminSipAccount, AdminSipServer, Assignee, AssigneeKey, AssigneeType,
    Assignment, CreateAssignmentRequest, CreateSipAccountRequest, PasswordState, SipAccountPage,
    SipServerFields, SipServerPage, SipServerRef, SipServerSummary, UpdateAssignmentRequest,
    UpdateSipAccountRequest,
};
use crate::auth::{
    AuthorizationCode, AuthorizationCodeGrant, AuthorizeQuery, ChallengeField, ChallengeOption,
    ChallengeRequest, ChallengeResponse, ChallengeStep, ClientId, CodeChallengeMethod, FieldKind,
    OAuthError, OAuthErrorCode, RefreshTokenGrant, ResponseType, RevokeRequest, StepError,
    TokenRequest, TokenResponse, TokenType, TokenTypeHint,
};
use crate::capabilities::Capability;
use crate::credentials::CredentialsResponse;
use crate::device::{Device, DeviceStatus, DeviceUpdate, HpkeSuite, Platform, PushRegistration};
use crate::discovery::{
    AuthMethod, Branding, DiscoveryDocument, Endpoint, Endpoints, Flow, Issuer, MethodType,
};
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
pub const BEARER_SCHEME: &str = "bearer";
pub const CONSOLE_SCHEME: &str = "console";
pub const CONSOLE_COOKIE: &str = "__Host-hail-console";
const EXTENSIBLE_ENUM: &str = "x-extensible-enum";

pub(crate) fn extensible_union_json(
    tag: &str,
    branches: Vec<(&str, schemars::Schema)>,
) -> schemars::Schema {
    let known: Vec<&str> = branches.iter().map(|(value, _)| *value).collect();
    let mut items: Vec<Value> = branches
        .into_iter()
        .map(|(value, schema)| {
            json!({
                "allOf": [
                    Value::from(schema),
                    {
                        "type": "object",
                        "properties": { tag: { "type": "string", "enum": [value] } },
                        "required": [tag]
                    }
                ]
            })
        })
        .collect();
    items.push(json!({
        "type": "object",
        "properties": { tag: { "type": "string", EXTENSIBLE_ENUM: known } },
        "required": [tag]
    }));
    schemars::json_schema!({ "anyOf": items })
}

fn tag_object(tag: &str, property: ObjectBuilder) -> ObjectBuilder {
    ObjectBuilder::new()
        .schema_type(Type::Object)
        .property(tag, property.schema_type(Type::String))
        .required(tag)
}

pub(crate) fn extensible_union_openapi(tag: &str, branches: &[(&str, &str)]) -> RefOr<Schema> {
    let known: Vec<&str> = branches.iter().map(|(value, _)| *value).collect();
    let mut union = AnyOfBuilder::new();
    for (value, schema_name) in branches {
        union = union.item(
            AllOfBuilder::new()
                .item(Ref::from_schema_name(*schema_name))
                .item(tag_object(
                    tag,
                    ObjectBuilder::new().enum_values(Some([*value])),
                )),
        );
    }
    let extensions = ExtensionsBuilder::new()
        .add(EXTENSIBLE_ENUM, json!(known))
        .build();
    let union = union
        .item(tag_object(
            tag,
            ObjectBuilder::new().extensions(Some(extensions)),
        ))
        .build();
    RefOr::T(Schema::AnyOf(union))
}

struct BearerScheme;

impl Modify for BearerScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let scheme =
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build());
        openapi
            .components
            .get_or_insert_with(Components::default)
            .add_security_scheme(BEARER_SCHEME, scheme);
    }
}

struct ConsoleScheme;

impl Modify for ConsoleScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let scheme = SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(CONSOLE_COOKIE)));
        openapi
            .components
            .get_or_insert_with(Components::default)
            .add_security_scheme(CONSOLE_SCHEME, scheme);
    }
}

#[derive(OpenApi)]
#[openapi(
    info(title = "Hail API", version = "1.0.0"),
    modifiers(&BearerScheme, &ConsoleScheme),
    paths(
        crate::operations::discovery,
        crate::operations::authorize,
        crate::operations::authorize_form,
        crate::operations::challenge,
        crate::operations::token,
        crate::operations::revoke,
        crate::operations::profile,
        crate::operations::credentials,
        crate::operations::device,
        crate::operations::update_device,
        crate::operations::events,
        crate::admin_sip_operations::list_sip_servers,
        crate::admin_sip_operations::create_sip_server,
        crate::admin_sip_operations::get_sip_server,
        crate::admin_sip_operations::update_sip_server,
        crate::admin_sip_operations::delete_sip_server,
        crate::admin_sip_operations::list_sip_accounts,
        crate::admin_sip_operations::create_sip_account,
        crate::admin_sip_operations::get_sip_account,
        crate::admin_sip_operations::update_sip_account,
        crate::admin_sip_operations::delete_sip_account,
        crate::admin_sip_operations::create_assignment,
        crate::admin_sip_operations::update_assignment,
        crate::admin_sip_operations::delete_assignment,
    ),
    components(schemas(
        Secret,
        Timestamp,
        HpkePublicKey,
        CaPin,
        DiscoveryDocument,
        Issuer,
        Endpoint,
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
        AuthorizationCodeGrant,
        RefreshTokenGrant,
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
        AdminNat,
        AdminNatMode,
        SipServerFields,
        AdminSipServer,
        SipServerSummary,
        SipServerPage,
        SipServerRef,
        AssigneeType,
        AssigneeKey,
        Assignee,
        Assignment,
        PasswordState,
        AdminSipAccount,
        SipAccountPage,
        CreateSipAccountRequest,
        UpdateSipAccountRequest,
        CreateAssignmentRequest,
        UpdateAssignmentRequest,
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
