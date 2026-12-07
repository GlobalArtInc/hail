mod audit;
mod devices;
mod groups;
pub mod operations;
mod policies;
pub mod policy_operations;
mod session;
mod sip;
mod sip_check;
pub mod sip_check_operations;
pub mod sip_operations;
pub mod user_operations;
mod users;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub use audit::{
    AuditActor, AuditActorType, AuditCategory, AuditDetails, AuditDiffRow, AuditEntry, AuditPeriod,
    AuditResult,
};
pub use devices::AdminDevice;
pub use groups::{CreateGroupRequest, Group, GroupSource, GroupSummary, UpdateGroupRequest};
pub use policies::{
    AdminAuthMethod, AdminAuthMethodList, AudioCodec, AuthMethodOrderRequest, EffectiveEntry,
    EffectivePolicy, IgnoredChange, PasswordSettings, PolicyKey, PolicyLayer, PolicyLayerInput,
    PolicyScope, PolicySettings, PolicySource, UpdateAuthMethodRequest,
};
pub use session::{AdminIdentity, AdminRole, AdminSession, ServerInfo};
pub use sip::{
    AdminNat, AdminNatMode, AdminSipAccount, AdminSipServer, Assignee, AssigneeKey, AssigneeType,
    Assignment, CreateAssignmentRequest, CreateSipAccountRequest, PageQuery, PasswordState,
    SipAccountListQuery, SipAccountPage, SipServerFields, SipServerPage, SipServerRef,
    SipServerSummary, UpdateAssignmentRequest, UpdateSipAccountRequest,
};
pub use sip_check::{
    SipCheckAdvice, SipCheckAdviceCode, SipCheckOverall, SipCheckResolution,
    SipCheckResolutionError, SipCheckResolutionMethod, SipCheckTarget, SipCheckTls,
    SipCheckTransport, SipProbe, SipProbeClass, SipProbeOutcome, SipServerCheck,
    SipServerCheckRequest, SipTlsVerdict,
};
pub use users::{
    AssignmentVia, CreateUserRequest, CreateUserResponse, PasswordSpec, ResetPasswordRequest,
    ResetPasswordResponse, UpdateUserRequest, User, UserAccountEntry, UserAccountOrderRequest,
    UserAttributes, UserDetail, UserStatus,
};

pub const ADMIN_PREFIX: &str = "/api/v1/admin";
pub const IDEMPOTENCY_KEY: &str = "Idempotency-Key";
pub const IDEMPOTENCY_REPLAYED: &str = "Idempotency-Replayed";
pub const CSRF_TOKEN: &str = "X-CSRF-Token";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct GroupRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct UserRef {
    pub id: String,
    pub display_name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AccountRef {
    pub id: String,
    pub label: String,
    pub aor: String,
}

macro_rules! page {
    ($name:ident, $item:ty) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
        pub struct $name {
            pub items: Vec<$item>,
            pub next_cursor: Option<String>,
            pub total: Option<u64>,
        }
    };
}

page!(UserPage, User);
page!(GroupPage, GroupSummary);
page!(MemberPage, UserRef);
page!(DevicePage, AdminDevice);
page!(AuditPage, AuditEntry);
