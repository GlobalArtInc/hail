use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::capabilities::Capability;
use crate::discovery::Branding;
use crate::error::{DocumentError, ValidationError};
use crate::keys::CaPin;
use crate::tolerant::{NeedsUpdate, Tolerant, UpdateReason, Validate, diagnose_paths, fits};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ManualAccounts {
    Allow,
    Deny,
    AllowDomains,
    ViewOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Recording {
    Off,
    OnDemand,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AutoUpdate {
    Auto,
    Ask,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Opus,
    Pcmu,
    Pcma,
    G722,
    Vp8,
    H264,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<ProfileUser>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct ProfileUser {
    pub display_name: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AccountState<'a> {
    Ready(&'a Account),
    NeedsUpdate(NeedsUpdate),
}

#[derive(Deserialize)]
struct SchemaVersionOnly {
    schema_version: u32,
}

impl Profile {
    pub fn peek_schema_version(text: &str) -> Result<u32, DocumentError> {
        serde_json::from_str::<SchemaVersionOnly>(text)
            .map(|peeked| peeked.schema_version)
            .map_err(|error| DocumentError::Json(error.to_string()))
    }

    pub fn account_states(&self, capabilities: &[Capability]) -> Vec<AccountState<'_>> {
        self.accounts
            .iter()
            .map(|entry| match entry {
                Tolerant::Parsed(account) => {
                    let missing = account.missing_capabilities(capabilities);
                    if missing.is_empty() {
                        AccountState::Ready(account)
                    } else {
                        AccountState::NeedsUpdate(NeedsUpdate {
                            id: Some(account.id.clone()),
                            label: Some(account.sip_server.label().to_owned()),
                            reason: UpdateReason::UnsupportedRequires { tokens: missing },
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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolicyNotes {
    pub fell_back_keys: Vec<String>,
    pub dropped_codecs: Vec<String>,
    pub dropped_entries: Vec<String>,
}

impl PolicyNotes {
    pub fn is_empty(&self) -> bool {
        self.fell_back_keys.is_empty()
            && self.dropped_codecs.is_empty()
            && self.dropped_entries.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, JsonSchema, ToSchema)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<AutoUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_versions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_lifetime_days: Option<u32>,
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
    #[serde(skip)]
    pub notes: PolicyNotes,
}

impl Policy {
    pub fn needs_update(&self) -> bool {
        !self.notes.is_empty()
    }

    pub fn account_limit(&self) -> Option<u32> {
        self.max_accounts.filter(|limit| *limit > 0)
    }
}

fn policy_value<T: DeserializeOwned>(
    map: &Map<String, Value>,
    key: &str,
    fallback: Option<T>,
    notes: &mut PolicyNotes,
) -> Option<T> {
    match map.get(key) {
        None | Some(Value::Null) => None,
        Some(value) => match T::deserialize(value) {
            Ok(parsed) => Some(parsed),
            Err(_) => {
                notes.fell_back_keys.push(key.to_owned());
                fallback
            }
        },
    }
}

fn filtered_list<T: DeserializeOwned>(
    value: Option<&Value>,
    path: &str,
    notes: &mut PolicyNotes,
) -> (Vec<T>, bool) {
    match value {
        None | Some(Value::Null) => (Vec::new(), false),
        Some(Value::Array(items)) => {
            let kept: Vec<T> = items
                .iter()
                .filter_map(|item| T::deserialize(item).ok())
                .collect();
            let dropped = kept.len() != items.len();
            (kept, dropped)
        }
        Some(_) => {
            notes.fell_back_keys.push(path.to_owned());
            (Vec::new(), false)
        }
    }
}

fn policy_list(map: &Map<String, Value>, key: &str, notes: &mut PolicyNotes) -> Vec<String> {
    let (kept, dropped) = filtered_list(map.get(key), key, notes);
    if dropped {
        notes.dropped_entries.push(key.to_owned());
    }
    kept
}

fn codec_names(value: Option<&Value>, path: &str, notes: &mut PolicyNotes) -> Vec<Codec> {
    let (kept, dropped) = filtered_list(value, path, notes);
    if dropped {
        notes.dropped_codecs.push(path.to_owned());
    }
    kept
}

fn codec_list(value: Option<&Value>, path: &str, notes: &mut PolicyNotes) -> Option<CodecList> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(CodecList {
            audio: codec_names(map.get("audio"), &format!("{path}.audio"), notes),
            video: codec_names(map.get("video"), &format!("{path}.video"), notes),
        }),
        Some(_) => {
            notes.fell_back_keys.push(path.to_owned());
            None
        }
    }
}

fn codec_policy(value: Option<&Value>, notes: &mut PolicyNotes) -> Option<CodecPolicy> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(CodecPolicy {
            desktop: codec_list(map.get("desktop"), "codecs.desktop", notes),
            mobile_cellular: codec_list(
                map.get("mobile_cellular"),
                "codecs.mobile_cellular",
                notes,
            ),
            mobile_wifi: codec_list(map.get("mobile_wifi"), "codecs.mobile_wifi", notes),
        }),
        Some(_) => {
            notes.fell_back_keys.push("codecs".to_owned());
            None
        }
    }
}

impl<'de> Deserialize<'de> for Policy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = Map::<String, Value>::deserialize(deserializer)?;
        let mut notes = PolicyNotes::default();
        let n = &mut notes;
        let policy = Self {
            manual_accounts: policy_value(&map, "manual_accounts", Some(ManualAccounts::Deny), n),
            manual_account_domains: policy_list(&map, "manual_account_domains", n),
            recording: policy_value(&map, "recording", Some(Recording::Off), n),
            offline_grace_days: policy_value(&map, "offline_grace_days", None, n),
            srtp_required: policy_value(&map, "srtp_required", Some(true), n),
            auto_update: policy_value(&map, "auto_update", Some(AutoUpdate::Ask), n),
            allowed_versions: policy_value(&map, "allowed_versions", None, n),
            session_lifetime_days: policy_value(&map, "session_lifetime_days", None, n),
            show_sip_domains: policy_value(&map, "show_sip_domains", None, n),
            codecs: codec_policy(map.get("codecs"), n),
            max_accounts: policy_value(&map, "max_accounts", None, n),
            max_devices: policy_value(&map, "max_devices", None, n),
            device_unregister_cooldown_days: policy_value(
                &map,
                "device_unregister_cooldown_days",
                None,
                n,
            ),
            locked: policy_list(&map, "locked", n),
            notes: std::mem::take(n),
        };
        Ok(policy)
    }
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
    pub audio: Vec<Codec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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

    fn diagnose(raw: &Value) -> UpdateReason {
        diagnose_paths(
            raw,
            &[
                ("credential_mode", fits::<CredentialMode>),
                ("sip_server.transport", fits::<Transport>),
                ("sip_server.srtp", fits::<Srtp>),
                ("sip_server.dtmf", fits::<Dtmf>),
                ("sip_server.nat.mode", fits::<NatMode>),
            ],
            &[
                "id",
                "aor",
                "credential_mode",
                "sip_server.id",
                "sip_server.domain",
            ],
        )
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
