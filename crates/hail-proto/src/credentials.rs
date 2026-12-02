use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::Secret;
use crate::error::ValidationError;
use crate::profile::CredentialMode;
use crate::timestamp::Timestamp;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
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
