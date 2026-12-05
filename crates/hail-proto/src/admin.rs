use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::profile::{AutoUpdate, ManualAccounts};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
    ToSchema,
)]
pub enum PolicyKey {
    #[serde(rename = "manual_accounts")]
    ManualAccounts,
    #[serde(rename = "srtp_required")]
    SrtpRequired,
    #[serde(rename = "offline_grace_days")]
    OfflineGraceDays,
    #[serde(rename = "codecs.desktop.audio")]
    DesktopAudioCodecs,
    #[serde(rename = "max_accounts")]
    MaxAccounts,
    #[serde(rename = "auto_update")]
    AutoUpdate,
    #[serde(rename = "allowed_versions")]
    AllowedVersions,
    #[serde(rename = "session_lifetime_days")]
    SessionLifetimeDays,
}

impl PolicyKey {
    pub const ALL: [PolicyKey; 8] = [
        PolicyKey::ManualAccounts,
        PolicyKey::SrtpRequired,
        PolicyKey::OfflineGraceDays,
        PolicyKey::DesktopAudioCodecs,
        PolicyKey::MaxAccounts,
        PolicyKey::AutoUpdate,
        PolicyKey::AllowedVersions,
        PolicyKey::SessionLifetimeDays,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PolicyKey::ManualAccounts => "manual_accounts",
            PolicyKey::SrtpRequired => "srtp_required",
            PolicyKey::OfflineGraceDays => "offline_grace_days",
            PolicyKey::DesktopAudioCodecs => "codecs.desktop.audio",
            PolicyKey::MaxAccounts => "max_accounts",
            PolicyKey::AutoUpdate => "auto_update",
            PolicyKey::AllowedVersions => "allowed_versions",
            PolicyKey::SessionLifetimeDays => "session_lifetime_days",
        }
    }

    pub fn parse(text: &str) -> Option<PolicyKey> {
        PolicyKey::ALL.into_iter().find(|key| key.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodec {
    Opus,
    G722,
    Pcmu,
    Pcma,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_accounts: Option<ManualAccounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub srtp_required: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_grace_days: Option<u32>,
    #[serde(
        rename = "codecs.desktop.audio",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub desktop_audio_codecs: Option<Vec<AudioCodec>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_accounts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<AutoUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_versions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_lifetime_days: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicyLayerInput {
    pub settings: PolicySettings,
    pub locked_keys: Vec<PolicyKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PolicyScope {
    Org,
    Group { id: String, name: String },
    User { id: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PolicySource {
    Default,
    Org,
    Group { id: String, name: String },
    User { id: String, name: String },
}

impl From<PolicyScope> for PolicySource {
    fn from(scope: PolicyScope) -> PolicySource {
        match scope {
            PolicyScope::Org => PolicySource::Org,
            PolicyScope::Group { id, name } => PolicySource::Group { id, name },
            PolicyScope::User { id, name } => PolicySource::User { id, name },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct EffectiveEntry<T> {
    pub value: T,
    pub source: PolicySource,
    #[schema(required = true)]
    #[schemars(required)]
    pub locked_by: Option<PolicyScope>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct EffectivePolicy {
    pub manual_accounts: EffectiveEntry<ManualAccounts>,
    pub srtp_required: EffectiveEntry<bool>,
    pub offline_grace_days: EffectiveEntry<u32>,
    #[serde(rename = "codecs.desktop.audio")]
    pub desktop_audio_codecs: EffectiveEntry<Vec<AudioCodec>>,
    pub max_accounts: EffectiveEntry<u32>,
    pub auto_update: EffectiveEntry<AutoUpdate>,
    pub allowed_versions: EffectiveEntry<String>,
    pub session_lifetime_days: EffectiveEntry<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct IgnoredChange {
    pub key: PolicyKey,
    pub locked_by: PolicyScope,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct PolicyLayer {
    pub scope: PolicyScope,
    pub settings: PolicySettings,
    pub locked_keys: Vec<PolicyKey>,
    pub effective: EffectivePolicy,
    pub ignored: Vec<IgnoredChange>,
    pub etag: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordSettings {
    pub min_length: u32,
    pub lockout_after: u32,
    pub lockout_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AdminAuthMethod {
    pub id: String,
    #[serde(rename = "type")]
    pub method_type: String,
    pub label: String,
    pub enabled: bool,
    pub position: i32,
    pub user_count: u64,
    #[schema(required = true)]
    #[schemars(required)]
    pub settings: Option<PasswordSettings>,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AdminAuthMethodList {
    pub items: Vec<AdminAuthMethod>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAuthMethodRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<PasswordSettings>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AuthMethodOrderRequest {
    pub method_ids: Vec<String>,
}
