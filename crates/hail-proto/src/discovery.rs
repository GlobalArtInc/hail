use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use url::{Host, Url};
use utoipa::ToSchema;

use crate::error::{DocumentError, InvalidValue, ValidationError};
use crate::tolerant::{Tolerant, UpdateReason, Validate, diagnose_paths};

open_enum! {
    Flow {
        Challenge => "challenge",
        Browser => "browser",
        Negotiate => "negotiate",
        Device => "device",
    }
}

open_enum! {
    MethodType {
        Password => "password",
        Oidc => "oidc",
        Saml => "saml",
        Kerberos => "kerberos",
        Ldap => "ldap",
    }
}

const ISSUER_PATTERN: &str = r"^https?://[^/?#@\\\s]+(/[^?#@\\\s]*)?$";
const ENDPOINT_PATTERN: &str = r#"^/([!-"$-.0->@-\[\]-~][!-"$->@-\[\]-~]*)?$"#;

fn is_loopback(host: Host<&str>) -> bool {
    match host {
        Host::Domain(name) => name == "localhost" || name.ends_with(".localhost"),
        Host::Ipv4(address) => IpAddr::V4(address).is_loopback(),
        Host::Ipv6(address) => IpAddr::V6(address).is_loopback(),
    }
}

fn has_forbidden_char(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\\' | '?' | '#'))
}

#[derive(Clone, PartialEq, Eq)]
pub struct Issuer {
    url: Url,
    text: String,
}

impl Issuer {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn url(&self) -> &Url {
        &self.url
    }
}

impl fmt::Display for Issuer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for Issuer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Issuer({})", self.text)
    }
}

impl FromStr for Issuer {
    type Err = InvalidValue;

    fn from_str(text: &str) -> Result<Self, InvalidValue> {
        let invalid = InvalidValue("issuer");
        if has_forbidden_char(text) || text.contains('@') {
            return Err(invalid);
        }
        let url = Url::parse(text).map_err(|_| invalid)?;
        let canonical = url.as_str();
        if canonical != text && canonical.strip_suffix('/') != Some(text) {
            return Err(invalid);
        }
        let host = url.host().ok_or(invalid)?;
        let empty_label = matches!(host, Host::Domain(name) if name.split('.').any(str::is_empty));
        if empty_label || url.port() == Some(0) {
            return Err(invalid);
        }
        let scheme_allowed = match url.scheme() {
            "https" => true,
            "http" => is_loopback(host),
            _ => false,
        };
        if !scheme_allowed
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid);
        }
        let serialized = url.as_str();
        let text = serialized
            .strip_suffix('/')
            .unwrap_or(serialized)
            .to_owned();
        Ok(Self { url, text })
    }
}

impl Serialize for Issuer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for Issuer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }
}

impl JsonSchema for Issuer {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Issuer".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "format": "uri",
            "pattern": ISSUER_PATTERN
        })
    }
}

impl utoipa::PartialSchema for Issuer {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .format(Some(utoipa::openapi::schema::SchemaFormat::Custom(
                "uri".to_owned(),
            )))
            .pattern(Some(ISSUER_PATTERN))
            .build()
            .into()
    }
}

impl ToSchema for Issuer {}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Endpoint(String);

impl Endpoint {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_dot_segment(segment: &str) -> bool {
    matches!(
        segment.to_ascii_lowercase().as_str(),
        "." | ".." | "%2e" | "%2e%2e" | ".%2e" | "%2e."
    )
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Endpoint({})", self.0)
    }
}

impl FromStr for Endpoint {
    type Err = InvalidValue;

    fn from_str(text: &str) -> Result<Self, InvalidValue> {
        let invalid = InvalidValue("endpoint path");
        let rest = text.strip_prefix('/').ok_or(invalid)?;
        if !text.is_ascii()
            || rest.starts_with('/')
            || has_forbidden_char(text)
            || rest.split('/').any(is_dot_segment)
        {
            return Err(invalid);
        }
        Ok(Self(text.to_owned()))
    }
}

impl Serialize for Endpoint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Endpoint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }
}

impl JsonSchema for Endpoint {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Endpoint".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": ENDPOINT_PATTERN
        })
    }
}

impl utoipa::PartialSchema for Endpoint {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .pattern(Some(ENDPOINT_PATTERN))
            .build()
            .into()
    }
}

impl ToSchema for Endpoint {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointName {
    Authorize,
    Token,
    Challenge,
    Revoke,
}

impl EndpointName {
    pub const ALL: [Self; 4] = [Self::Authorize, Self::Token, Self::Challenge, Self::Revoke];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authorize => "authorize",
            Self::Token => "token",
            Self::Challenge => "challenge",
            Self::Revoke => "revoke",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DiscoveryDocument {
    pub issuer: Issuer,
    pub name: String,
    pub api: Vec<u32>,
    pub min_client_version: String,
    #[serde(default)]
    pub dev_mode: bool,
    #[schemars(with = "Vec<AuthMethod>")]
    #[schema(value_type = Vec<AuthMethod>)]
    pub auth_methods: Vec<Tolerant<AuthMethod>>,
    pub endpoints: Endpoints,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branding: Option<Branding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpop_signing_alg_values_supported: Option<Vec<String>>,
}

impl DiscoveryDocument {
    pub fn parse(text: &str) -> Result<Self, DocumentError> {
        let document: Self =
            serde_json::from_str(text).map_err(|error| DocumentError::Json(error.to_string()))?;
        document.validate()?;
        Ok(document)
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        EndpointName::ALL
            .into_iter()
            .try_for_each(|name| self.endpoint_url(name).map(drop))
    }

    pub fn verify_source(&self, fetched_from: &Url) -> Result<(), ValidationError> {
        if fetched_from.origin() == self.issuer.url().origin() {
            Ok(())
        } else {
            Err(ValidationError::UntrustedSource)
        }
    }

    pub fn endpoint_url(&self, name: EndpointName) -> Result<Url, ValidationError> {
        let base = self.issuer.url();
        let resolved = base
            .join(self.endpoints.get(name).as_str())
            .map_err(|_| ValidationError::CrossOriginEndpoint(name.as_str()))?;
        if resolved.origin() != base.origin() {
            return Err(ValidationError::CrossOriginEndpoint(name.as_str()));
        }
        Ok(resolved)
    }

    pub fn methods(&self) -> impl Iterator<Item = &AuthMethod> {
        self.auth_methods.iter().filter_map(Tolerant::parsed)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AuthMethod {
    pub id: String,
    pub r#type: MethodType,
    pub label: String,
    pub flow: Flow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spn: Option<String>,
}

impl Validate for AuthMethod {
    fn validate(&self) -> Result<(), ValidationError> {
        if !self.r#type.is_known() {
            return Err(ValidationError::UnknownValue("type"));
        }
        if !self.flow.is_known() {
            return Err(ValidationError::UnknownValue("flow"));
        }
        Ok(())
    }

    fn diagnose(raw: &Value) -> UpdateReason {
        diagnose_paths(raw, &[], &["id", "type", "label", "flow"])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Endpoints {
    pub authorize: Endpoint,
    pub token: Endpoint,
    pub challenge: Endpoint,
    pub revoke: Endpoint,
}

impl Endpoints {
    pub fn get(&self, name: EndpointName) -> &Endpoint {
        match name {
            EndpointName::Authorize => &self.authorize,
            EndpointName::Token => &self.token,
            EndpointName::Challenge => &self.challenge,
            EndpointName::Revoke => &self.revoke,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Branding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
}
