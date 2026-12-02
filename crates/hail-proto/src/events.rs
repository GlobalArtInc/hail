use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::FormBody;
use crate::timestamp::Timestamp;

pub const CLOSE_ACCESS_TOKEN_EXPIRED: u16 = 4001;
pub const CLOSE_SESSION_REVOKED: u16 = 4003;

open_enum! {
    EventType {
        ProfileChanged => "profile_changed",
        SessionRevoked => "session_revoked",
        DeviceRevoked => "device_revoked",
        DirectoryChanged => "directory_changed",
        Resync => "resync",
        PushTest => "push_test",
        CallLogChanged => "call_log_changed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct EventEnvelope {
    pub id: String,
    pub r#type: EventType,
    pub time: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl FormBody for EventsQuery {}

#[derive(
    Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema, IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct EventsQuery {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::auth::non_empty"
    )]
    #[schemars(with = "String")]
    #[schema(value_type = String, required = false)]
    #[param(value_type = String, required = false)]
    pub last_event_id: Option<String>,
}
