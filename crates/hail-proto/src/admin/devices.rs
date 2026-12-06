use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::UserRef;
use crate::device::DeviceStatus;
use crate::timestamp::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct AdminDevice {
    pub id: String,
    pub user: UserRef,
    pub platform: String,
    pub os_version: Option<String>,
    pub model: Option<String>,
    pub app_version: String,
    pub core_version: String,
    pub status: DeviceStatus,
    pub last_seen: Timestamp,
    pub push_registered: bool,
    pub revoked_at: Option<Timestamp>,
    pub revoked_by: Option<UserRef>,
    pub etag: String,
}
