use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::Deserialize;

use super::{ConfigError, env_number, within};

const DEFAULT_SIP_CHECK_PER_MINUTE: u32 = 6;
const SIP_CHECK_PER_MINUTE: RangeInclusive<u32> = 1..=60;
const ALLOW_PRIVATE_ENV: &str = "HAIL_ADMIN_SIP_CHECK_ALLOW_PRIVATE";
const PER_MINUTE_ENV: &str = "HAIL_ADMIN_SIP_CHECK_PER_MINUTE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminConfig {
    pub sip_check_allow_private: bool,
    pub sip_check_per_minute: u32,
}

impl Default for AdminConfig {
    fn default() -> AdminConfig {
        AdminConfig {
            sip_check_allow_private: false,
            sip_check_per_minute: DEFAULT_SIP_CHECK_PER_MINUTE,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawAdmin {
    sip_check_allow_private: Option<bool>,
    sip_check_per_minute: Option<u32>,
}

impl RawAdmin {
    pub(super) fn overlay(self, top: RawAdmin) -> RawAdmin {
        RawAdmin {
            sip_check_allow_private: top.sip_check_allow_private.or(self.sip_check_allow_private),
            sip_check_per_minute: top.sip_check_per_minute.or(self.sip_check_per_minute),
        }
    }
}

fn env_flag(env: &BTreeMap<String, String>, name: &str) -> Result<Option<bool>, ConfigError> {
    env.get(name)
        .map(|value| match value.trim() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            _ => Err(ConfigError::Invalid(format!(
                "{name} must be true or false"
            ))),
        })
        .transpose()
}

pub(super) fn from_env(env: &BTreeMap<String, String>) -> Result<RawAdmin, ConfigError> {
    Ok(RawAdmin {
        sip_check_allow_private: env_flag(env, ALLOW_PRIVATE_ENV)?,
        sip_check_per_minute: env_number(env, PER_MINUTE_ENV)?,
    })
}

pub(super) fn parse(raw: &RawAdmin) -> Result<AdminConfig, ConfigError> {
    Ok(AdminConfig {
        sip_check_allow_private: raw.sip_check_allow_private.unwrap_or(false),
        sip_check_per_minute: within(
            "admin.sip_check_per_minute",
            raw.sip_check_per_minute,
            DEFAULT_SIP_CHECK_PER_MINUTE,
            &SIP_CHECK_PER_MINUTE,
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn sip_checks_stay_public_and_six_a_minute_unless_configured() {
        let defaults = parse(&RawAdmin::default()).unwrap();
        assert_eq!(defaults, AdminConfig::default());
        assert!(!defaults.sip_check_allow_private);
        assert_eq!(defaults.sip_check_per_minute, 6);
        let file: RawAdmin =
            toml::from_str("sip_check_allow_private = true\nsip_check_per_minute = 2\n").unwrap();
        let raw = file.overlay(from_env(&env(&[(ALLOW_PRIVATE_ENV, "false")])).unwrap());
        assert_eq!(
            parse(&raw).unwrap(),
            AdminConfig {
                sip_check_allow_private: false,
                sip_check_per_minute: 2,
            }
        );
        let raw = from_env(&env(&[(ALLOW_PRIVATE_ENV, "1"), (PER_MINUTE_ENV, "60")])).unwrap();
        assert!(parse(&raw).unwrap().sip_check_allow_private);
        for (value, accepted) in [("0", false), ("1", true), ("60", true), ("61", false)] {
            let raw = from_env(&env(&[(PER_MINUTE_ENV, value)])).unwrap();
            assert_eq!(parse(&raw).is_ok(), accepted, "{value}");
        }
        assert!(from_env(&env(&[(ALLOW_PRIVATE_ENV, "yes")])).is_err());
        let both = env(&[
            ("HAIL_DATABASE_URL", "postgres://hail@db.example/hail"),
            (ALLOW_PRIVATE_ENV, "true"),
            (PER_MINUTE_ENV, "2"),
        ]);
        assert!(super::super::unknown_env_keys(&both).is_empty());
        let loaded = super::super::Config::load(None, &both).unwrap();
        assert_eq!(
            loaded.admin,
            AdminConfig {
                sip_check_allow_private: true,
                sip_check_per_minute: 2,
            }
        );
        assert!(toml::from_str::<RawAdmin>("sip_check_allow_loopback = true").is_err());
    }
}
