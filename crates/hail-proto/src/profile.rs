use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::capabilities::Capability;
use crate::discovery::Branding;
use crate::error::ValidationError;
use crate::keys::CaPin;
use crate::tolerant::{NeedsUpdate, Tolerant, Validate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CredentialMode {
    Static,
    Edge,
    Ephemeral,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    #[default]
    Auto,
    Udp,
    Tcp,
    Tls,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Srtp {
    Off,
    #[default]
    Optional,
    Required,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Dtmf {
    #[default]
    Rfc2833,
    Info,
    Inband,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum NatMode {
    #[default]
    None,
    Stun,
    Ice,
    Turn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ManualAccounts {
    Allow,
    Deny,
    AllowDomains,
}

impl ManualAccounts {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            "allow_domains" => Some(Self::AllowDomains),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for ManualAccounts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(value.as_str().and_then(Self::parse).unwrap_or(Self::Deny))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Recording {
    Off,
    OnDemand,
    Always,
}

impl Recording {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "off" => Some(Self::Off),
            "on_demand" => Some(Self::OnDemand),
            "always" => Some(Self::Always),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Recording {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(value.as_str().and_then(Self::parse).unwrap_or(Self::Off))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Opus,
    Pcmu,
    Pcma,
    G722,
    Vp8,
    H264,
}

impl Codec {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "opus" => Some(Self::Opus),
            "pcmu" => Some(Self::Pcmu),
            "pcma" => Some(Self::Pcma),
            "g722" => Some(Self::G722),
            "vp8" => Some(Self::Vp8),
            "h264" => Some(Self::H264),
            _ => None,
        }
    }
}

fn known_codecs<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Codec>, D::Error> {
    let values = Vec::<Value>::deserialize(deserializer)?;
    Ok(values
        .iter()
        .filter_map(|value| value.as_str().and_then(Codec::parse))
        .collect())
}

fn default_true() -> bool {
    true
}

fn default_register_expires() -> u32 {
    3600
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Profile {
    pub schema_version: u32,
    pub organisation: Organisation,
    pub policy: Policy,
    #[schemars(with = "Vec<Account>")]
    #[schema(value_type = Vec<Account>)]
    pub accounts: Vec<Tolerant<Account>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<DirectorySettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voicemail: Option<VoicemailSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdateSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushSettings>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AccountState<'a> {
    Ready(&'a Account),
    NeedsUpdate(NeedsUpdate),
}

impl Profile {
    pub fn account_states(&self, capabilities: &[Capability]) -> Vec<AccountState<'_>> {
        self.accounts
            .iter()
            .map(|entry| match entry {
                Tolerant::Parsed(account) => {
                    let missing = account.missing_capabilities(capabilities);
                    if missing.is_empty() {
                        AccountState::Ready(account)
                    } else {
                        let names: Vec<&str> = missing.iter().map(Capability::as_str).collect();
                        AccountState::NeedsUpdate(NeedsUpdate {
                            id: Some(account.id.clone()),
                            label: Some(account.sip_server.label().to_owned()),
                            reason: format!("requires {}", names.join(" ")),
                            raw: serde_json::to_value(account).unwrap_or(Value::Null),
                        })
                    }
                }
                Tolerant::NeedsUpdate(update) => AccountState::NeedsUpdate(update.clone()),
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Organisation {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branding: Option<Branding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DirectorySettings {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct VoicemailSettings {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct UpdateSettings {
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct PushSettings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Policy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_accounts: Option<ManualAccounts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual_account_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<Recording>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_grace_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub srtp_required: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "known_codecs"
    )]
    pub allowed_codecs: Vec<Codec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_sip_domains: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codecs: Option<CodecPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_accounts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_devices: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_unregister_cooldown_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct CodecPolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<CodecList>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobile_cellular: Option<CodecList>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobile_wifi: Option<CodecList>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct CodecList {
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "known_codecs"
    )]
    pub audio: Vec<Codec>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "known_codecs"
    )]
    pub video: Vec<Codec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Edge {
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Account {
    pub id: String,
    pub aor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<Capability>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<Edge>,
    #[serde(default)]
    pub unique_user_per_registration: bool,
    pub sip_server: SipServer,
}

impl Account {
    pub fn missing_capabilities(&self, capabilities: &[Capability]) -> Vec<Capability> {
        self.requires
            .iter()
            .filter(|required| !required.is_known() || !capabilities.contains(required))
            .cloned()
            .collect()
    }

    pub fn supported_by(&self, capabilities: &[Capability]) -> bool {
        self.missing_capabilities(capabilities).is_empty()
    }
}

impl Validate for Account {
    fn validate(&self) -> Result<(), ValidationError> {
        let edge_mode = self.credential_mode == CredentialMode::Edge;
        if edge_mode != self.edge.is_some() {
            return Err(ValidationError::EdgeModeMismatch);
        }
        if self.edge.is_some() && !self.requires.contains(&Capability::Edge) {
            return Err(ValidationError::EdgeNotRequired);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct SipServer {
    pub id: String,
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registrar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound_proxy: Option<String>,
    #[serde(default)]
    pub force_outbound_proxy: bool,
    #[serde(default = "default_true")]
    pub register: bool,
    #[serde(default = "default_register_expires")]
    pub register_expires: u32,
    #[serde(default)]
    pub transport: Transport,
    #[serde(default)]
    pub srtp: Srtp,
    #[serde(default)]
    pub allow_self_signed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ca_pins: Vec<CaPin>,
    #[serde(default = "default_true")]
    pub rport: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive: Option<u32>,
    #[serde(default)]
    pub nat: Nat,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_dns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_ranges: Option<PortRanges>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dial_plan: Vec<DialPlanRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voicemail_number: Option<String>,
    #[serde(default)]
    pub pai: bool,
    #[serde(default)]
    pub dtmf: Dtmf,
}

impl SipServer {
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.domain)
    }

    pub fn keepalive_seconds(&self) -> u32 {
        self.keepalive.unwrap_or(match self.transport {
            Transport::Udp => 25,
            Transport::Auto | Transport::Tcp | Transport::Tls => 30,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Nat {
    #[serde(default)]
    pub mode: NatMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct PortRange {
    pub min: u16,
    pub max: u16,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct PortRanges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sip: Option<PortRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtp_audio: Option<PortRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtp_video: Option<PortRange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DialPlanRule {
    pub pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
    pub action: String,
}
