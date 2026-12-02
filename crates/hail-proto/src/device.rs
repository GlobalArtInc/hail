use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::keys::HpkePublicKey;
use crate::timestamp::Timestamp;

open_enum! {
    Platform {
        Macos => "macos",
        Ios => "ios",
        Android => "android",
        Windows => "windows",
        Linux => "linux",
    }
}

open_enum! {
    DeviceStatus {
        Active => "active",
        Revoked => "revoked",
    }
}

impl DeviceStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, ToSchema)]
pub enum HpkeSuite {
    #[serde(rename = "x25519-sha256-chacha20poly1305")]
    X25519Sha256Chacha20Poly1305,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct PushRegistration {
    pub handle: String,
    pub hpke_public_key: HpkePublicKey,
    pub hpke_suite: HpkeSuite,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DeviceUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    #[serde(default)]
    pub push: Option<PushRegistration>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct Device {
    pub id: String,
    pub platform: Platform,
    pub app_version: String,
    pub core_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    pub status: DeviceStatus,
    pub last_seen: Timestamp,
    #[serde(default)]
    pub push_registered: bool,
}
