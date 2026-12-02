use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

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
    pub auth_methods: Vec<AuthMethod>,
    pub endpoints: Endpoints,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branding: Option<Branding>,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub challenge: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Branding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
}
