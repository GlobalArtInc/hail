use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::time::Duration;

use serde::Deserialize;

use super::{ConfigError, SECONDS_PER_DAY, env_number, within};

const DEFAULT_RETENTION_DAYS: u64 = 365;
const RETENTION_DAYS: RangeInclusive<u64> = 30..=3650;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditConfig {
    pub retention: Duration,
}

impl Default for AuditConfig {
    fn default() -> AuditConfig {
        AuditConfig {
            retention: Duration::from_secs(DEFAULT_RETENTION_DAYS * SECONDS_PER_DAY),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawAudit {
    retention_days: Option<u64>,
}

impl RawAudit {
    pub(super) fn overlay(self, top: RawAudit) -> RawAudit {
        RawAudit {
            retention_days: top.retention_days.or(self.retention_days),
        }
    }
}

pub(super) fn from_env(env: &BTreeMap<String, String>) -> Result<RawAudit, ConfigError> {
    Ok(RawAudit {
        retention_days: env_number(env, "HAIL_AUDIT_RETENTION_DAYS")?,
    })
}

pub(super) fn parse(raw: &RawAudit) -> Result<AuditConfig, ConfigError> {
    let days = within(
        "audit.retention_days",
        raw.retention_days,
        DEFAULT_RETENTION_DAYS,
        &RETENTION_DAYS,
    )?;
    Ok(AuditConfig {
        retention: Duration::from_secs(days * SECONDS_PER_DAY),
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
    fn retention_defaults_to_a_year_and_keeps_its_bounds() {
        assert_eq!(parse(&RawAudit::default()).unwrap(), AuditConfig::default());
        assert_eq!(
            AuditConfig::default().retention,
            Duration::from_secs(365 * SECONDS_PER_DAY)
        );
        for (days, accepted) in [("29", false), ("30", true), ("3650", true), ("3651", false)] {
            let raw = from_env(&env(&[("HAIL_AUDIT_RETENTION_DAYS", days)])).unwrap();
            assert_eq!(parse(&raw).is_ok(), accepted, "{days}");
        }
        let file = RawAudit {
            retention_days: Some(90),
        };
        let raw = file.overlay(from_env(&env(&[("HAIL_AUDIT_RETENTION_DAYS", "120")])).unwrap());
        assert_eq!(
            parse(&raw).unwrap().retention,
            Duration::from_secs(120 * SECONDS_PER_DAY)
        );
    }
}
