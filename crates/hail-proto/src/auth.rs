use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::Secret;
use crate::error::{FormError, ValidationError};

open_enum! {
    ClientId {
        Desktop => "hail-desktop",
        Ios => "hail-ios",
        Android => "hail-android",
        Cli => "hail-cli",
        Console => "hail-console",
    }
}

impl ClientId {
    pub fn has_device(&self) -> bool {
        matches!(self, Self::Desktop | Self::Ios | Self::Android | Self::Cli)
    }
}

open_enum! {
    FieldKind {
        Text => "text",
        Secret => "secret",
        Otp => "otp",
        Choice => "choice",
    }
}

open_enum! {
    TokenType {
        Bearer => "Bearer",
        Dpop => "DPoP",
    }
}

open_enum! {
    TokenTypeHint {
        RefreshToken => "refresh_token",
        AccessToken => "access_token",
    }
}

open_enum! {
    OAuthErrorCode {
        InvalidRequest => "invalid_request",
        InvalidClient => "invalid_client",
        InvalidGrant => "invalid_grant",
        InvalidSession => "invalid_session",
        UnauthorizedClient => "unauthorized_client",
        UnsupportedGrantType => "unsupported_grant_type",
        InvalidScope => "invalid_scope",
        AccessDenied => "access_denied",
        TemporarilyUnavailable => "temporarily_unavailable",
        ServerError => "server_error",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResponseType {
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub enum CodeChallengeMethod {
    S256,
}

pub const RESERVED_PARAMETERS: [&str; 7] = [
    "client_id",
    "response_type",
    "method",
    "auth_session",
    "code_challenge",
    "code_challenge_method",
    "device_id",
];

pub fn validate_field_name(name: &str) -> Result<(), ValidationError> {
    let mut chars = name.chars();
    let valid = name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !valid {
        return Err(ValidationError::InvalidFieldName(name.to_owned()));
    }
    if RESERVED_PARAMETERS.contains(&name) {
        return Err(ValidationError::ReservedFieldName(name.to_owned()));
    }
    Ok(())
}

pub trait FormBody: Serialize + DeserializeOwned {
    fn validate(&self) -> Result<(), ValidationError> {
        Ok(())
    }

    fn to_form(&self) -> Result<String, FormError> {
        self.validate()?;
        serde_urlencoded::to_string(self).map_err(|error| FormError::Encode(error.to_string()))
    }

    fn from_form(text: &str) -> Result<Self, FormError> {
        let value: Self = serde_urlencoded::from_str(text)
            .map_err(|error| FormError::Decode(error.to_string()))?;
        value.validate()?;
        Ok(value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct ChallengeRequest {
    pub client_id: ClientId,
    pub response_type: ResponseType,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_session: Option<Secret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_challenge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_challenge_method: Option<CodeChallengeMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(flatten)]
    pub inputs: BTreeMap<String, Secret>,
}

impl FormBody for ChallengeRequest {
    fn validate(&self) -> Result<(), ValidationError> {
        self.inputs
            .keys()
            .try_for_each(|name| validate_field_name(name))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuthorizeQuery {
    pub client_id: ClientId,
    pub response_type: ResponseType,
    pub method: String,
    pub redirect_uri: String,
    pub state: String,
    pub code_challenge: String,
    pub code_challenge_method: CodeChallengeMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

impl FormBody for AuthorizeQuery {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(tag = "grant_type", rename_all = "snake_case")]
pub enum TokenRequest {
    AuthorizationCode {
        client_id: ClientId,
        code: Secret,
        code_verifier: Secret,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        redirect_uri: Option<String>,
    },
    RefreshToken {
        client_id: ClientId,
        refresh_token: Secret,
    },
    #[serde(other)]
    Unsupported,
}

impl FormBody for TokenRequest {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct RevokeRequest {
    pub client_id: ClientId,
    pub token: Secret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_type_hint: Option<TokenTypeHint>,
}

impl FormBody for RevokeRequest {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct TokenResponse {
    pub access_token: Secret,
    pub token_type: TokenType,
    pub expires_in: u64,
    pub refresh_token: Secret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct OAuthError {
    pub error: OAuthErrorCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct ChallengeOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct ChallengeField {
    pub name: String,
    pub kind: FieldKind,
    pub label: String,
    #[serde(default = "default_required")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<ChallengeOption>>,
}

fn default_required() -> bool {
    true
}

impl ChallengeField {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_field_name(&self.name)?;
        match (&self.kind, &self.options) {
            (FieldKind::Choice, Some(options)) if !options.is_empty() => Ok(()),
            (FieldKind::Choice, _) => Err(ValidationError::ChoiceWithoutOptions(self.name.clone())),
            (FieldKind::Unknown(_), _) => Ok(()),
            (_, None) => Ok(()),
            (_, Some(_)) => Err(ValidationError::OptionsOnNonChoice(self.name.clone())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct StepError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct ChallengeStep {
    pub auth_session: Secret,
    pub step: String,
    pub fields: Vec<ChallengeField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<StepError>,
}

impl ChallengeStep {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let mut seen = BTreeSet::new();
        for field in &self.fields {
            field.validate()?;
            if !seen.insert(field.name.as_str()) {
                return Err(ValidationError::DuplicateFieldName(field.name.clone()));
            }
        }
        Ok(())
    }

    pub fn needs_newer_client(&self) -> bool {
        self.fields.iter().any(|field| !field.kind.is_known())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AuthorizationCode {
    pub authorization_code: Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ChallengeResponse {
    Step(ChallengeStep),
    Code(AuthorizationCode),
    #[serde(other)]
    Unsupported,
}

impl ChallengeResponse {
    pub fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Step(step) => step.validate(),
            Self::Code(_) | Self::Unsupported => Ok(()),
        }
    }
}
