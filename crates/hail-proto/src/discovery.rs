use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;

use crate::error::{DocumentError, ValidationError};
use crate::tolerant::{Tolerant, Validate};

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DiscoveryDocument {
    pub issuer: String,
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
        let issuer = Url::parse(&self.issuer).map_err(|_| ValidationError::InvalidIssuer)?;
        if !matches!(issuer.scheme(), "http" | "https") || issuer.host_str().is_none() {
            return Err(ValidationError::InvalidIssuer);
        }
        let endpoints = [
            ("authorize", &self.endpoints.authorize),
            ("token", &self.endpoints.token),
            ("challenge", &self.endpoints.challenge),
            ("revoke", &self.endpoints.revoke),
        ];
        for (name, value) in endpoints {
            let resolved = issuer
                .join(value)
                .map_err(|_| ValidationError::CrossOriginEndpoint(name))?;
            if resolved.origin() != issuer.origin() {
                return Err(ValidationError::CrossOriginEndpoint(name));
            }
        }
        Ok(())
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
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub challenge: String,
    pub revoke: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Branding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
}
