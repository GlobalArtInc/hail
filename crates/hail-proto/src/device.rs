use std::fmt;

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

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct PushRegistration {
    pub handle: String,
    pub hpke_public_key: HpkePublicKey,
    pub hpke_suite: HpkeSuite,
}

impl fmt::Debug for PushRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushRegistration")
            .field("handle", &"[redacted]")
            .field("hpke_public_key", &"[redacted]")
            .field("hpke_suite", &self.hpke_suite)
            .finish()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_output_of_a_device_update_hides_the_push_handle_and_key() {
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
        let update = DeviceUpdate {
            model: Some("iPhone16,2".to_owned()),
            os_version: None,
            push: Some(PushRegistration {
                handle: format!("apns:sandbox:{token}"),
                hpke_public_key: key.parse().unwrap(),
                hpke_suite: HpkeSuite::X25519Sha256Chacha20Poly1305,
            }),
        };
        let printed = format!("{update:?} {update:#?}");
        for hidden in [token, key, "apns:"] {
            assert!(!printed.contains(hidden), "{printed}");
        }
        assert!(printed.contains("iPhone16,2") && printed.contains("X25519Sha256Chacha20Poly1305"));
    }
}
