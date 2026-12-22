use std::collections::BTreeMap;

use serde::Deserialize;

use super::{ConfigError, env_flag};

const GRAVATAR_ENV: &str = "HAIL_AVATARS_GRAVATAR";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarsConfig {
    pub gravatar: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawAvatars {
    gravatar: Option<bool>,
}

impl RawAvatars {
    pub(super) fn overlay(self, top: RawAvatars) -> RawAvatars {
        RawAvatars {
            gravatar: top.gravatar.or(self.gravatar),
        }
    }
}

pub(super) fn from_env(env: &BTreeMap<String, String>) -> Result<RawAvatars, ConfigError> {
    Ok(RawAvatars {
        gravatar: env_flag(env, GRAVATAR_ENV)?,
    })
}

pub(super) fn parse(raw: &RawAvatars) -> AvatarsConfig {
    AvatarsConfig {
        gravatar: raw.gravatar.unwrap_or(false),
    }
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
    fn gravatar_stays_off_unless_the_operator_turns_it_on() {
        assert!(!parse(&RawAvatars::default()).gravatar);
        let file: RawAvatars = toml::from_str("gravatar = true\n").unwrap();
        assert!(parse(&RawAvatars::default().overlay(file)).gravatar);
        let file: RawAvatars = toml::from_str("gravatar = true\n").unwrap();
        let raw = file.overlay(from_env(&env(&[(GRAVATAR_ENV, "false")])).unwrap());
        assert!(!parse(&raw).gravatar);
        for (value, expected) in [("1", true), ("true", true), ("0", false), ("false", false)] {
            let raw = from_env(&env(&[(GRAVATAR_ENV, value)])).unwrap();
            assert_eq!(parse(&raw).gravatar, expected, "{value}");
        }
        assert!(from_env(&env(&[(GRAVATAR_ENV, "yes")])).is_err());
        assert!(toml::from_str::<RawAvatars>("gravatar = \"true\"").is_err());
        assert!(toml::from_str::<RawAvatars>("base_url = \"http://127.0.0.1\"").is_err());
        let both = env(&[
            ("HAIL_DATABASE_URL", "postgres://hail@db.example/hail"),
            ("HAIL_SERVER_PUBLIC_URL", "https://hail.example.com"),
            (GRAVATAR_ENV, "true"),
        ]);
        assert!(super::super::unknown_env_keys(&both).is_empty());
        let loaded = super::super::Config::load(None, &both).unwrap();
        assert_eq!(loaded.avatars, AvatarsConfig { gravatar: true });
        assert!(loaded.discovery_config().unwrap().gravatar);
        let defaults = env(&[
            ("HAIL_DATABASE_URL", "postgres://hail@db.example/hail"),
            ("HAIL_SERVER_PUBLIC_URL", "https://hail.example.com"),
        ]);
        let loaded = super::super::Config::load(None, &defaults).unwrap();
        assert!(!loaded.avatars.gravatar);
        assert!(!loaded.discovery_config().unwrap().gravatar);
    }
}
