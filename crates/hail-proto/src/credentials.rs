use schemars::JsonSchema;
use serde::de;
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

use crate::Secret;
use crate::error::ValidationError;
use crate::profile::CredentialMode;
use crate::timestamp::Timestamp;

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema, ToSchema)]
pub struct CredentialsResponse {
    pub account_id: String,
    pub mode: CredentialMode,
    pub auth_user: String,
    pub password: Secret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
}

impl CredentialsResponse {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let ephemeral = self.mode == CredentialMode::Ephemeral;
        if ephemeral != self.expires_at.is_some() {
            return Err(ValidationError::ExpiresAtMismatch);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct CredentialsWire {
    account_id: String,
    mode: CredentialMode,
    auth_user: String,
    password: Secret,
    #[serde(default)]
    realm: Option<String>,
    #[serde(default)]
    expires_at: Option<Timestamp>,
}

impl<'de> Deserialize<'de> for CredentialsResponse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = CredentialsWire::deserialize(deserializer)?;
        let response = Self {
            account_id: wire.account_id,
            mode: wire.mode,
            auth_user: wire.auth_user,
            password: wire.password,
            realm: wire.realm,
            expires_at: wire.expires_at,
        };
        response.validate().map_err(de::Error::custom)?;
        Ok(response)
    }
}
