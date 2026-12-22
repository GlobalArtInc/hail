use std::collections::BTreeMap;

use hail_proto::profile::{Srtp, Transport};
use serde::Serialize;

use crate::wire::calls::{CallFailureWire, CallWire};
use crate::wire::diagnostics::CallStatsWire;
use crate::wire::signin::SignInWire;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WireState {
    pub core: CoreWire,
    pub secret_store: SecretStoreWire,
    pub session: SessionWire,
    pub user: Option<UserWire>,
    pub sign_in: SignInWire,
    pub accounts: Vec<AccountWire>,
    pub manual_policy: ManualPolicyWire,
    pub calls: Vec<CallWire>,
    pub last_call_failure: Option<CallFailureWire>,
    pub do_not_disturb: bool,
    pub audio: AudioWire,
    pub diagnostics: DiagnosticsWire,
    pub history: HistoryWire,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreStatus {
    Stopped,
    Starting,
    Running,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreWire {
    pub status: CoreStatus,
    pub data_dir_ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretBackendWire {
    DataProtectionKeychain,
    SecretService,
    LoginKeychain,
    Memory,
    Ephemeral,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretStoreWire {
    pub backend: SecretBackendWire,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    None,
    SignedIn,
    PersonalOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerWire {
    pub domain: String,
    pub name: String,
    pub dev_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWire {
    pub kind: SessionKind,
    pub revoked: bool,
    pub server: Option<ServerWire>,
    pub reachable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserWire {
    pub name: String,
    pub email: String,
    pub id: Option<String>,
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Provisioned,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatusWire {
    Registered,
    Registering,
    Failed,
    WaitingNetwork,
    OffByPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualDetailsWire {
    pub display_name: Option<String>,
    pub username: String,
    pub auth_user: Option<String>,
    pub domain: String,
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: Srtp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountWire {
    pub id: String,
    pub kind: AccountKind,
    pub label: String,
    pub address: String,
    pub auth_user: Option<String>,
    pub locked: bool,
    pub status: AccountStatusWire,
    pub registration_failure: Option<RegistrationFailureWire>,
    pub manual: Option<ManualDetailsWire>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationReasonWire {
    Credentials,
    Forbidden,
    Limit,
    NotFound,
    Tls,
    Server,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationFailureWire {
    pub reason: RegistrationReasonWire,
    pub status: Option<u16>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualPolicyWire {
    Allow,
    Deny,
    AllowDomains,
    ViewOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceWire {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoleWire {
    pub choice: String,
    pub active: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AudioWire {
    pub available: bool,
    pub inputs: Vec<DeviceWire>,
    pub outputs: Vec<DeviceWire>,
    pub capture: RoleWire,
    pub playback: RoleWire,
    pub ring: RoleWire,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceWire {
    pub on: bool,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiagnosticsWire {
    pub trace: TraceWire,
    pub stats: BTreeMap<String, CallStatsWire>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryWire {
    pub rev: u64,
    pub seen_until_ms: u64,
}

pub const DEFAULT_ROLE: &str = "default";

impl Default for RoleWire {
    fn default() -> RoleWire {
        RoleWire {
            choice: DEFAULT_ROLE.to_owned(),
            active: None,
        }
    }
}

impl AudioWire {
    pub fn unavailable() -> AudioWire {
        AudioWire {
            available: false,
            inputs: Vec::new(),
            outputs: Vec::new(),
            capture: RoleWire::default(),
            playback: RoleWire::default(),
            ring: RoleWire::default(),
        }
    }
}

impl Default for DiagnosticsWire {
    fn default() -> DiagnosticsWire {
        DiagnosticsWire {
            trace: TraceWire {
                on: false,
                expires_at_ms: None,
            },
            stats: BTreeMap::new(),
        }
    }
}

impl SessionWire {
    pub fn none() -> SessionWire {
        SessionWire {
            kind: SessionKind::None,
            revoked: false,
            server: None,
            reachable: true,
        }
    }
}
