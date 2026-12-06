use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::Secret;
use crate::keys::CaPin;
use crate::profile::{CredentialMode, Dtmf, Srtp, Transport};
use crate::timestamp::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdminNatMode {
    None,
    Stun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AdminNat {
    pub mode: AdminNatMode,
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipServerFields {
    pub label: String,
    pub domain: String,
    #[schema(required = true, minimum = 1, maximum = 65535)]
    pub port: Option<u16>,
    #[schema(required = true)]
    pub registrar: Option<String>,
    #[schema(required = true)]
    pub outbound_proxy: Option<String>,
    pub register: bool,
    #[schema(minimum = 60, maximum = 86400)]
    pub register_expires: u32,
    pub transport: Transport,
    pub srtp: Srtp,
    pub allow_self_signed: bool,
    pub ca_pins: Vec<CaPin>,
    pub rport: bool,
    #[schema(required = true, minimum = 5, maximum = 300)]
    pub keepalive: Option<u32>,
    pub nat: AdminNat,
    pub dtmf: Dtmf,
    #[schema(required = true)]
    pub voicemail_number: Option<String>,
    pub credential_mode: CredentialMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AdminSipServer {
    #[serde(flatten)]
    pub fields: SipServerFields,
    pub id: String,
    pub account_count: u64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipServerSummary {
    pub id: String,
    pub label: String,
    pub domain: String,
    #[schema(required = true)]
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: Srtp,
    pub register_expires: u32,
    pub credential_mode: CredentialMode,
    pub account_count: u64,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipServerPage {
    pub items: Vec<SipServerSummary>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    #[schema(required = true)]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipServerRef {
    pub id: String,
    pub label: String,
    pub domain: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssigneeType {
    User,
    Group,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssigneeKey {
    #[serde(rename = "type")]
    pub assignee_type: AssigneeType,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Assignee {
    User {
        id: String,
        name: String,
    },
    Group {
        id: String,
        name: String,
        member_count: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Assignment {
    pub id: String,
    pub assignee: Assignee,
    #[schema(minimum = 1)]
    pub position: u32,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PasswordState {
    pub set: bool,
    #[schema(required = true)]
    pub changed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AdminSipAccount {
    pub id: String,
    pub sip_server: SipServerRef,
    pub user: String,
    pub aor: String,
    pub auth_user: String,
    pub display_name: String,
    #[schema(required = true)]
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    pub password: PasswordState,
    pub assignments: Vec<Assignment>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SipAccountPage {
    pub items: Vec<AdminSipAccount>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    #[schema(required = true)]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSipAccountRequest {
    pub sip_server_id: String,
    pub user: String,
    pub auth_user: String,
    pub display_name: String,
    #[schema(required = true)]
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    #[schema(value_type = String, format = Password, write_only)]
    pub password: Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateSipAccountRequest {
    pub sip_server_id: String,
    pub user: String,
    pub auth_user: String,
    pub display_name: String,
    #[schema(required = true)]
    pub call_display: Option<String>,
    pub credential_mode: CredentialMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = Password, write_only)]
    pub password: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateAssignmentRequest {
    pub assignee: AssigneeKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 1)]
    pub position: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAssignmentRequest {
    #[schema(minimum = 1)]
    pub position: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SipAccountListQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sip_server_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unassigned: Option<bool>,
}
