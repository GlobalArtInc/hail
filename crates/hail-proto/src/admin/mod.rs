mod audit;
mod devices;
mod groups;
pub mod operations;
mod session;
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
pub use session::{AdminIdentity, AdminRole, AdminSession, ServerInfo};
pub use users::{
    AssignmentVia, CreateUserRequest, CreateUserResponse, PasswordSpec, ResetPasswordRequest,
    ResetPasswordResponse, UpdateUserRequest, User, UserAccountEntry, UserAttributes, UserDetail,
    UserStatus,
};

pub const ADMIN_PREFIX: &str = "/api/v1/admin";
pub const IDEMPOTENCY_KEY: &str = "Idempotency-Key";
pub const IDEMPOTENCY_REPLAYED: &str = "Idempotency-Replayed";
pub const CSRF_TOKEN: &str = "X-CSRF-Token";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldErrorCode {
    Required,
    Invalid,
    TooShort,
    TooLong,
    OutOfRange,
    Taken,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct FieldError {
    pub field: String,
    pub code: FieldErrorCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl FieldError {
    pub fn new(field: impl Into<String>, code: FieldErrorCode) -> Self {
        Self {
            field: field.into(),
            code,
            detail: None,
        }
    }
}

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
