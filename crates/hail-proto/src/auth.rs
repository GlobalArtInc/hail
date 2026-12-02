use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::de::{self, DeserializeOwned, IntoDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use url::form_urlencoded;
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::Schema;
use utoipa::{IntoParams, PartialSchema, ToSchema};

use crate::Secret;
use crate::error::{FormError, ValidationError};
use crate::schema::{extensible_union_json, extensible_union_openapi};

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

pub fn validate_code_challenge(challenge: &str) -> Result<(), ValidationError> {
    let valid = (43..=128).contains(&challenge.len())
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'));
    if valid {
        Ok(())
    } else {
        Err(ValidationError::InvalidCodeChallenge)
    }
}

pub(crate) fn non_empty<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    match Option::<String>::deserialize(deserializer)? {
        None => Ok(None),
        Some(text) if text.is_empty() => Ok(None),
        Some(text) => {
            T::deserialize(IntoDeserializer::<D::Error>::into_deserializer(text)).map(Some)
        }
    }
}

fn required(value: String, name: &'static str) -> Result<String, ValidationError> {
    if value.is_empty() {
        Err(ValidationError::MissingParameter(name))
    } else {
        Ok(value)
    }
}

fn required_client(client_id: ClientId) -> Result<ClientId, ValidationError> {
    if client_id.as_str().is_empty() {
        Err(ValidationError::MissingParameter("client_id"))
    } else {
        Ok(client_id)
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

fn decode_component(raw: &str) -> Result<String, FormError> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let escaped = (byte == b'%')
            .then(|| bytes.get(index + 1).copied().and_then(hex_digit))
            .flatten()
            .zip(bytes.get(index + 2).copied().and_then(hex_digit));
        match (byte, escaped) {
            (b'%', Some((high, low))) => {
                decoded.push(high << 4 | low);
                index += 3;
            }
            (b'+', _) => {
                decoded.push(b' ');
                index += 1;
            }
            (other, _) => {
                decoded.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).map_err(|_| FormError::InvalidEncoding)
}

fn canonical_form(text: &str) -> Result<String, FormError> {
    let mut seen = BTreeSet::new();
    let mut kept = form_urlencoded::Serializer::new(String::new());
    for pair in text.split('&').filter(|pair| !pair.is_empty()) {
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_component(raw_key)?;
        let value = decode_component(raw_value)?;
        if !seen.insert(key.clone()) {
            return Err(FormError::DuplicateParameter);
        }
        if !value.is_empty() {
            kept.append_pair(&key, &value);
        }
    }
    Ok(kept.finish())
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
        let value: Self = serde_urlencoded::from_str(&canonical_form(text)?)
            .map_err(|error| FormError::Decode(error.to_string()))?;
        value.validate()?;
        Ok(value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema, ToSchema)]
pub struct ChallengeRequest {
    pub client_id: ClientId,
    pub response_type: ResponseType,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Secret")]
    #[schema(value_type = Secret, required = false)]
    pub auth_session: Option<Secret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[schema(value_type = String, required = false)]
    pub code_challenge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "CodeChallengeMethod")]
    #[schema(value_type = CodeChallengeMethod, required = false)]
    pub code_challenge_method: Option<CodeChallengeMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    #[schema(value_type = String, required = false)]
    pub device_id: Option<String>,
    #[serde(flatten)]
    pub inputs: BTreeMap<String, Secret>,
}

#[derive(Deserialize)]
struct ChallengeRequestWire {
    client_id: ClientId,
    response_type: ResponseType,
    method: String,
    #[serde(default, deserialize_with = "non_empty")]
    auth_session: Option<Secret>,
    #[serde(default, deserialize_with = "non_empty")]
    code_challenge: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    code_challenge_method: Option<CodeChallengeMethod>,
    #[serde(default, deserialize_with = "non_empty")]
    device_id: Option<String>,
    #[serde(flatten)]
    inputs: BTreeMap<String, Secret>,
}

impl TryFrom<ChallengeRequestWire> for ChallengeRequest {
    type Error = ValidationError;

    fn try_from(wire: ChallengeRequestWire) -> Result<Self, ValidationError> {
        let mut inputs = wire.inputs;
        inputs.retain(|_, value| !value.expose().is_empty());
        let request = Self {
            client_id: required_client(wire.client_id)?,
            response_type: wire.response_type,
            method: required(wire.method, "method")?,
            auth_session: wire.auth_session,
            code_challenge: wire.code_challenge,
            code_challenge_method: wire.code_challenge_method,
            device_id: wire.device_id,
            inputs,
        };
        request.validate()?;
        Ok(request)
    }
}

impl<'de> Deserialize<'de> for ChallengeRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ChallengeRequestWire::deserialize(deserializer)?;
        Self::try_from(wire).map_err(de::Error::custom)
    }
}

impl ChallengeRequest {
    pub fn first(
        client_id: ClientId,
        method: impl Into<String>,
        code_challenge: impl Into<String>,
        device_id: Option<String>,
        inputs: BTreeMap<String, Secret>,
    ) -> Result<Self, ValidationError> {
        let request = Self {
            client_id,
            response_type: ResponseType::Code,
            method: method.into(),
            auth_session: None,
            code_challenge: Some(code_challenge.into()),
            code_challenge_method: Some(CodeChallengeMethod::S256),
            device_id,
            inputs,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn subsequent(
        client_id: ClientId,
        method: impl Into<String>,
        auth_session: Secret,
        inputs: BTreeMap<String, Secret>,
    ) -> Result<Self, ValidationError> {
        let request = Self {
            client_id,
            response_type: ResponseType::Code,
            method: method.into(),
            auth_session: Some(auth_session),
            code_challenge: None,
            code_challenge_method: None,
            device_id: None,
            inputs,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn is_first(&self) -> bool {
        self.auth_session.is_none()
    }
}

impl FormBody for ChallengeRequest {
    fn validate(&self) -> Result<(), ValidationError> {
        self.inputs
            .keys()
            .try_for_each(|name| validate_field_name(name))?;
        if self
            .auth_session
            .as_ref()
            .is_some_and(|session| session.expose().is_empty())
        {
            return Err(ValidationError::MissingParameter("auth_session"));
        }
        match (&self.code_challenge, &self.code_challenge_method) {
            (Some(challenge), Some(_)) => validate_code_challenge(challenge),
            (Some(_), None) => Err(ValidationError::MissingParameter("code_challenge_method")),
            (None, Some(_)) => Err(ValidationError::MissingParameter("code_challenge")),
            (None, None) if self.is_first() => {
                Err(ValidationError::MissingParameter("code_challenge"))
            }
            (None, None) => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema, ToSchema, IntoParams)]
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
    #[schemars(with = "String")]
    #[schema(value_type = String, required = false)]
    #[param(value_type = String, required = false)]
    pub device_id: Option<String>,
}

#[derive(Deserialize)]
struct AuthorizeQueryWire {
    client_id: ClientId,
    response_type: ResponseType,
    method: String,
    redirect_uri: String,
    state: String,
    code_challenge: String,
    code_challenge_method: CodeChallengeMethod,
    #[serde(default, deserialize_with = "non_empty")]
    device_id: Option<String>,
}

impl TryFrom<AuthorizeQueryWire> for AuthorizeQuery {
    type Error = ValidationError;

    fn try_from(wire: AuthorizeQueryWire) -> Result<Self, ValidationError> {
        let query = Self {
            client_id: required_client(wire.client_id)?,
            response_type: wire.response_type,
            method: required(wire.method, "method")?,
            redirect_uri: required(wire.redirect_uri, "redirect_uri")?,
            state: required(wire.state, "state")?,
            code_challenge: required(wire.code_challenge, "code_challenge")?,
            code_challenge_method: wire.code_challenge_method,
            device_id: wire.device_id,
        };
        query.validate()?;
        Ok(query)
    }
}

impl<'de> Deserialize<'de> for AuthorizeQuery {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = AuthorizeQueryWire::deserialize(deserializer)?;
        Self::try_from(wire).map_err(de::Error::custom)
    }
}

impl FormBody for AuthorizeQuery {
    fn validate(&self) -> Result<(), ValidationError> {
        validate_code_challenge(&self.code_challenge)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AuthorizationCodeGrant {
    pub client_id: ClientId,
    pub code: Secret,
    pub code_verifier: Secret,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "non_empty"
    )]
    #[schemars(with = "String")]
    #[schema(value_type = String, required = false)]
    pub redirect_uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct RefreshTokenGrant {
    pub client_id: ClientId,
    pub refresh_token: Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "grant_type", rename_all = "snake_case")]
pub enum TokenRequest {
    AuthorizationCode(AuthorizationCodeGrant),
    RefreshToken(RefreshTokenGrant),
    #[serde(other)]
    Unsupported,
}

impl FormBody for TokenRequest {
    fn to_form(&self) -> Result<String, FormError> {
        if matches!(self, Self::Unsupported) {
            return Err(FormError::Encode(
                "an unsupported grant type cannot be encoded".to_owned(),
            ));
        }
        serde_urlencoded::to_string(self).map_err(|error| FormError::Encode(error.to_string()))
    }
}

impl JsonSchema for TokenRequest {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TokenRequest".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let branches = vec![
            (
                "authorization_code",
                generator.subschema_for::<AuthorizationCodeGrant>(),
            ),
            (
                "refresh_token",
                generator.subschema_for::<RefreshTokenGrant>(),
            ),
        ];
        extensible_union_json("grant_type", branches)
    }
}

impl PartialSchema for TokenRequest {
    fn schema() -> RefOr<Schema> {
        extensible_union_openapi(
            "grant_type",
            &[
                ("authorization_code", "AuthorizationCodeGrant"),
                ("refresh_token", "RefreshTokenGrant"),
            ],
        )
    }
}

impl ToSchema for TokenRequest {
    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((
            AuthorizationCodeGrant::name().into_owned(),
            AuthorizationCodeGrant::schema(),
        ));
        AuthorizationCodeGrant::schemas(schemas);
        schemas.push((
            RefreshTokenGrant::name().into_owned(),
            RefreshTokenGrant::schema(),
        ));
        RefreshTokenGrant::schemas(schemas);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct RevokeRequest {
    pub client_id: ClientId,
    pub token: Secret,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "non_empty"
    )]
    #[schemars(with = "TokenTypeHint")]
    #[schema(value_type = TokenTypeHint, required = false)]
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

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema, ToSchema)]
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

#[derive(Deserialize)]
struct ChallengeFieldWire {
    name: String,
    kind: FieldKind,
    label: String,
    #[serde(default = "default_required")]
    required: bool,
    #[serde(default)]
    options: Option<Vec<ChallengeOption>>,
}

impl<'de> Deserialize<'de> for ChallengeField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ChallengeFieldWire::deserialize(deserializer)?;
        let field = Self {
            name: wire.name,
            kind: wire.kind,
            label: wire.label,
            required: wire.required,
            options: wire.options,
        };
        field.validate().map_err(de::Error::custom)?;
        Ok(field)
    }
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

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema, ToSchema)]
pub struct ChallengeStep {
    pub auth_session: Secret,
    pub step: String,
    pub fields: Vec<ChallengeField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<StepError>,
}

#[derive(Deserialize)]
struct ChallengeStepWire {
    auth_session: Secret,
    step: String,
    fields: Vec<ChallengeField>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error: Option<StepError>,
}

impl<'de> Deserialize<'de> for ChallengeStep {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ChallengeStepWire::deserialize(deserializer)?;
        let step = Self {
            auth_session: wire.auth_session,
            step: wire.step,
            fields: wire.fields,
            message: wire.message,
            error: wire.error,
        };
        step.validate().map_err(de::Error::custom)?;
        Ok(step)
    }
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

impl JsonSchema for ChallengeResponse {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ChallengeResponse".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let branches = vec![
            ("step", generator.subschema_for::<ChallengeStep>()),
            ("code", generator.subschema_for::<AuthorizationCode>()),
        ];
        extensible_union_json("status", branches)
    }
}

impl PartialSchema for ChallengeResponse {
    fn schema() -> RefOr<Schema> {
        extensible_union_openapi(
            "status",
            &[("step", "ChallengeStep"), ("code", "AuthorizationCode")],
        )
    }
}

impl ToSchema for ChallengeResponse {
    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((ChallengeStep::name().into_owned(), ChallengeStep::schema()));
        ChallengeStep::schemas(schemas);
        schemas.push((
            AuthorizationCode::name().into_owned(),
            AuthorizationCode::schema(),
        ));
        AuthorizationCode::schemas(schemas);
    }
}
