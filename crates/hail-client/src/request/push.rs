use std::fmt;

use hail_proto::keys::HpkePublicKey;
use serde::Deserialize;

const TOKEN_LEN: usize = 64;
const MAX_ID_BYTES: usize = 128;
const MAX_MODEL_CHARS: usize = 128;
const MAX_OS_VERSION_CHARS: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PushWake {
    pub account_id: String,
    pub wake_id: String,
}

impl PushWake {
    pub(crate) fn usable(&self) -> bool {
        usable_id(&self.account_id) && usable_id(&self.wake_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushEnvironment {
    Sandbox,
    Production,
}

impl PushEnvironment {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            PushEnvironment::Sandbox => "sandbox",
            PushEnvironment::Production => "production",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PushRegister {
    pub token: String,
    pub environment: PushEnvironment,
    pub hpke_public_key: HpkePublicKey,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
}

impl PushRegister {
    pub(crate) fn usable(&self) -> bool {
        self.token.len() == TOKEN_LEN
            && self
                .token
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && usable_text(self.model.as_deref(), MAX_MODEL_CHARS)
            && usable_text(self.os_version.as_deref(), MAX_OS_VERSION_CHARS)
    }
}

impl fmt::Debug for PushRegister {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushRegister")
            .field("token", &"[redacted]")
            .field("environment", &self.environment)
            .field("hpke_public_key", &"[redacted]")
            .field("model", &self.model)
            .field("os_version", &self.os_version)
            .finish()
    }
}

fn usable_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_BYTES && !id.chars().any(char::is_control)
}

fn usable_text(text: Option<&str>, limit: usize) -> bool {
    text.is_none_or(|text| text.chars().count() <= limit && !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::request::Request;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";

    fn parse(cmd: &str, args: Value) -> Result<Request, serde_json::Error> {
        serde_json::from_value(json!({ "cmd": cmd, "args": args }))
    }

    fn register(token: &str) -> PushRegister {
        match parse(
            "push_register",
            json!({ "token": token, "environment": "sandbox", "hpkePublicKey": KEY }),
        ) {
            Ok(Request::PushRegister(args)) => args,
            other => panic!("not a push registration: {other:?}"),
        }
    }

    #[test]
    fn a_wake_names_an_account_and_a_wake_and_nothing_else() {
        let Ok(Request::PushWake(wake)) = parse(
            "push_wake",
            json!({ "accountId": "edge-1", "wakeId": "w-1" }),
        ) else {
            panic!("the wake does not parse");
        };
        assert_eq!(
            (wake.account_id.as_str(), wake.wake_id.as_str()),
            ("edge-1", "w-1")
        );
        assert!(wake.usable());
        for args in [
            json!({ "accountId": "edge-1" }),
            json!({ "accountId": "edge-1", "wakeId": 7 }),
            json!({ "accountId": "edge-1", "wakeId": "w-1", "call": "x" }),
            json!(null),
        ] {
            assert!(parse("push_wake", args.clone()).is_err(), "{args}");
        }
        for (account_id, wake_id) in [
            ("", "w-1".to_owned()),
            ("edge-1", String::new()),
            ("edge\n1", "w-1".to_owned()),
            ("edge-1", "w".repeat(MAX_ID_BYTES + 1)),
        ] {
            let wake = PushWake {
                account_id: account_id.to_owned(),
                wake_id: wake_id.clone(),
            };
            assert!(!wake.usable(), "{account_id:?} {wake_id:?}");
        }
        let longest = PushWake {
            account_id: "a".repeat(MAX_ID_BYTES),
            wake_id: "w".repeat(MAX_ID_BYTES),
        };
        assert!(longest.usable());
    }

    #[test]
    fn a_registration_takes_a_lower_case_hex_token_of_64_digits_only() {
        assert!(register(TOKEN).usable());
        for token in [
            TOKEN[..63].to_owned(),
            format!("{TOKEN}0"),
            TOKEN.to_uppercase(),
            format!("{}g", &TOKEN[..63]),
            String::new(),
        ] {
            assert!(!register(&token).usable(), "{token:?}");
        }
    }

    #[test]
    fn a_registration_may_name_the_model_and_system_version_within_their_limits() {
        let described = |model: Value, os_version: Value| -> PushRegister {
            match parse(
                "push_register",
                json!({
                    "token": TOKEN, "environment": "production", "hpkePublicKey": KEY,
                    "model": model, "osVersion": os_version
                }),
            ) {
                Ok(Request::PushRegister(args)) => args,
                other => panic!("not a push registration: {other:?}"),
            }
        };
        let full = described(json!("iPhone16,2"), json!("18.2"));
        assert_eq!(full.model.as_deref(), Some("iPhone16,2"));
        assert_eq!(full.os_version.as_deref(), Some("18.2"));
        assert!(full.usable());
        assert!(described(json!(null), json!(null)).usable());
        assert!(register(TOKEN).model.is_none());
        assert!(described(json!("é".repeat(MAX_MODEL_CHARS)), json!("1".repeat(64))).usable());
        for (model, os_version) in [
            (json!("é".repeat(MAX_MODEL_CHARS + 1)), json!("18.2")),
            (
                json!("iPhone16,2"),
                json!("1".repeat(MAX_OS_VERSION_CHARS + 1)),
            ),
            (json!("iPhone\n16"), json!("18.2")),
            (json!("iPhone16,2"), json!("18\u{0}2")),
        ] {
            assert!(
                !described(model.clone(), os_version.clone()).usable(),
                "{model} {os_version}"
            );
        }
        assert!(
            parse(
                "push_register",
                json!({ "token": TOKEN, "environment": "sandbox", "hpkePublicKey": KEY, "model": 7 })
            )
            .is_err()
        );
    }

    #[test]
    fn a_registration_names_a_known_environment_and_a_valid_key() {
        let production = parse(
            "push_register",
            json!({ "token": TOKEN, "environment": "production", "hpkePublicKey": KEY }),
        );
        assert!(matches!(
            production,
            Ok(Request::PushRegister(args)) if args.environment == PushEnvironment::Production
        ));
        for args in [
            json!({ "token": TOKEN, "environment": "development", "hpkePublicKey": KEY }),
            json!({ "token": TOKEN, "environment": "sandbox", "hpkePublicKey": "AQEB" }),
            json!({ "token": TOKEN, "environment": "sandbox" }),
            json!({ "token": TOKEN, "environment": "sandbox", "hpkePublicKey": KEY, "x": 1 }),
        ] {
            assert!(parse("push_register", args.clone()).is_err(), "{args}");
        }
    }

    #[test]
    fn the_token_and_key_never_reach_debug_output() {
        let printed = format!("{:?} {:#?}", register(TOKEN), register(TOKEN));
        assert!(!printed.contains(TOKEN), "{printed}");
        assert!(!printed.contains(KEY), "{printed}");
        assert!(printed.contains("[redacted]"));
    }
}
