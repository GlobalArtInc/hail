use std::ops::RangeInclusive;

use hail_proto::admin::PasswordSettings;
use serde_json::{Map, Value};

use super::PasswordPolicy;
use crate::signin::LockoutPolicy;

pub const MIN_LENGTH: RangeInclusive<u32> = 8..=128;
pub const LOCKOUT_AFTER: RangeInclusive<u32> = 3..=100;
pub const LOCKOUT_MINUTES: RangeInclusive<u32> = 1..=1440;

const MIN_LENGTH_KEY: &str = "min_length";
const LOCKOUT_AFTER_KEY: &str = "lockout_after";
const LOCKOUT_MINUTES_KEY: &str = "lockout_minutes";

fn clamp(value: u64, range: &RangeInclusive<u32>) -> u32 {
    let value = u32::try_from(value).unwrap_or(u32::MAX);
    value.clamp(*range.start(), *range.end())
}

pub fn defaults(policy: &PasswordPolicy, lockout: &LockoutPolicy) -> PasswordSettings {
    let pause_minutes = u64::try_from(lockout.max.whole_seconds())
        .unwrap_or(0)
        .div_ceil(60);
    PasswordSettings {
        min_length: clamp(
            u64::try_from(policy.min_chars).unwrap_or(u64::MAX),
            &MIN_LENGTH,
        ),
        lockout_after: clamp(u64::from(lockout.threshold), &LOCKOUT_AFTER),
        lockout_minutes: clamp(pause_minutes, &LOCKOUT_MINUTES),
    }
}

fn stored(config: &Value, key: &str, range: &RangeInclusive<u32>) -> Option<u32> {
    let value = config.get(key)?.as_u64()?;
    let value = u32::try_from(value).ok()?;
    range.contains(&value).then_some(value)
}

pub fn read(config: &Value, defaults: PasswordSettings) -> PasswordSettings {
    PasswordSettings {
        min_length: stored(config, MIN_LENGTH_KEY, &MIN_LENGTH).unwrap_or(defaults.min_length),
        lockout_after: stored(config, LOCKOUT_AFTER_KEY, &LOCKOUT_AFTER)
            .unwrap_or(defaults.lockout_after),
        lockout_minutes: stored(config, LOCKOUT_MINUTES_KEY, &LOCKOUT_MINUTES)
            .unwrap_or(defaults.lockout_minutes),
    }
}

pub fn write(config: &Value, settings: PasswordSettings) -> Value {
    let mut map = match config {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    map.insert(MIN_LENGTH_KEY.to_owned(), Value::from(settings.min_length));
    map.insert(
        LOCKOUT_AFTER_KEY.to_owned(),
        Value::from(settings.lockout_after),
    );
    map.insert(
        LOCKOUT_MINUTES_KEY.to_owned(),
        Value::from(settings.lockout_minutes),
    );
    Value::Object(map)
}

pub fn policy_for(base: PasswordPolicy, config: &Value) -> PasswordPolicy {
    match stored(config, MIN_LENGTH_KEY, &MIN_LENGTH) {
        Some(min_length) => PasswordPolicy {
            min_chars: usize::try_from(min_length).unwrap_or(base.min_chars),
            ..base
        },
        None => base,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use time::Duration;

    use super::*;

    fn base() -> PasswordPolicy {
        PasswordPolicy {
            min_chars: 12,
            max_bytes: 1024,
        }
    }

    #[test]
    fn the_stored_minimum_replaces_the_configured_one_within_its_range() {
        for (config, expected) in [
            (json!({}), 12),
            (json!({"min_length": 8}), 8),
            (json!({"min_length": 128}), 128),
            (json!({"min_length": 20}), 20),
            (json!({"min_length": 7}), 12),
            (json!({"min_length": 129}), 12),
            (json!({"min_length": "20"}), 12),
            (json!({"min_length": -20}), 12),
            (json!([]), 12),
        ] {
            assert_eq!(policy_for(base(), &config).min_chars, expected, "{config}");
            assert_eq!(policy_for(base(), &config).max_bytes, 1024);
        }
    }

    #[test]
    fn defaults_come_from_the_configuration_and_stay_in_the_contract_ranges() {
        let lockout = LockoutPolicy {
            threshold: 1000,
            max: Duration::seconds(61),
            ..LockoutPolicy::default()
        };
        let settings = defaults(&base(), &lockout);
        assert_eq!(settings.min_length, 12);
        assert_eq!(settings.lockout_after, 100);
        assert_eq!(settings.lockout_minutes, 2);
    }

    #[test]
    fn writing_keeps_other_members_and_reading_returns_what_was_written() {
        let settings = PasswordSettings {
            min_length: 9,
            lockout_after: 4,
            lockout_minutes: 30,
        };
        let config = write(&json!({"other": "kept"}), settings);
        assert_eq!(config["other"], "kept");
        let fallback = PasswordSettings {
            min_length: 12,
            lockout_after: 10,
            lockout_minutes: 15,
        };
        assert_eq!(read(&config, fallback), settings);
        assert_eq!(read(&json!({}), fallback), fallback);
    }
}
