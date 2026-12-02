use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

open_enum! {
    EventType {
        ProfileChanged => "profile_changed",
        SessionRevoked => "session_revoked",
        DeviceRevoked => "device_revoked",
        DirectoryChanged => "directory_changed",
        PushTest => "push_test",
        CallLogChanged => "call_log_changed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct EventEnvelope {
    pub id: String,
    pub r#type: EventType,
    pub time: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct EventsQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_event_id: Option<String>,
}
