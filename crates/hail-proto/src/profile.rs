use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::capabilities::Capability;
use crate::discovery::Branding;

open_enum! {
    CredentialMode {
        Static => "static",
        Edge => "edge",
        Ephemeral => "ephemeral",
    }
}

open_enum! {
    Transport {
        Auto => "auto",
        Udp => "udp",
        Tcp => "tcp",
        Tls => "tls",
    }
}

open_enum! {
    Srtp {
        Off => "off",
        Optional => "optional",
        Required => "required",
    }
}

open_enum! {
    Dtmf {
        Rfc2833 => "rfc2833",
        Info => "info",
        Inband => "inband",
    }
}

open_enum! {
    NatMode {
        None => "none",
        Stun => "stun",
        Ice => "ice",
        Turn => "turn",
    }
}

open_enum! {
    ManualAccounts {
        Allow => "allow",
        Deny => "deny",
        AllowDomains => "allow_domains",
    }
}

open_enum! {
    Recording {
        Off => "off",
        OnDemand => "on_demand",
        Always => "always",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Profile {
    pub schema_version: u32,
    pub organisation: Organisation,
    pub policy: Policy,
    pub accounts: Vec<Account>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<DirectorySettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voicemail: Option<VoicemailSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdateSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushSettings>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_codecs: Vec<String>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub video: Vec<String>,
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
    #[serde(default)]
    pub edge: bool,
    #[serde(default)]
    pub unique_user_per_registration: bool,
    pub sip_server: SipServer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct SipServer {
    pub id: String,
    pub label: String,
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registrar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound_proxy: Option<String>,
    #[serde(default)]
    pub force_outbound_proxy: bool,
    pub register: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register_expires: Option<u32>,
    pub transport: Transport,
    pub srtp: Srtp,
    #[serde(default)]
    pub allow_self_signed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_pin: Option<String>,
    pub rport: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nat: Option<Nat>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dtmf: Option<Dtmf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Nat {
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
