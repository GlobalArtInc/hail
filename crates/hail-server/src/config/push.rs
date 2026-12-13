use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::ConfigError;

const MODE_ENV: &str = "HAIL_PUSH_MODE";
const KEY_FILE_ENV: &str = "HAIL_PUSH_KEY_FILE";
const KEY_ID_ENV: &str = "HAIL_PUSH_KEY_ID";
const TEAM_ID_ENV: &str = "HAIL_PUSH_TEAM_ID";
const TOPIC_ENV: &str = "HAIL_PUSH_TOPIC";
const BASE_URL_ENV: &str = "HAIL_PUSH_BASE_URL";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectPush {
    pub key_file: PathBuf,
    pub key_id: String,
    pub team_id: String,
    pub topic: String,
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PushConfig {
    #[default]
    Off,
    Direct(DirectPush),
}

impl PushConfig {
    pub fn is_direct(&self) -> bool {
        matches!(self, PushConfig::Direct(_))
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawPush {
    mode: Option<String>,
    key_file: Option<PathBuf>,
    key_id: Option<String>,
    team_id: Option<String>,
    topic: Option<String>,
    base_url: Option<String>,
}

impl RawPush {
    pub(super) fn overlay(self, top: RawPush) -> RawPush {
        RawPush {
            mode: top.mode.or(self.mode),
            key_file: top.key_file.or(self.key_file),
            key_id: top.key_id.or(self.key_id),
            team_id: top.team_id.or(self.team_id),
            topic: top.topic.or(self.topic),
            base_url: top.base_url.or(self.base_url),
        }
    }
}

pub(super) fn from_env(env: &BTreeMap<String, String>) -> RawPush {
    let text = |name: &str| env.get(name).cloned();
    RawPush {
        mode: text(MODE_ENV),
        key_file: text(KEY_FILE_ENV).map(PathBuf::from),
        key_id: text(KEY_ID_ENV),
        team_id: text(TEAM_ID_ENV),
        topic: text(TOPIC_ENV),
        base_url: text(BASE_URL_ENV),
    }
}

fn required(value: Option<&str>, key: &str) -> Result<String, ConfigError> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            ConfigError::Invalid(format!("push.{key} is required when push.mode is `direct`"))
        })
}

pub(super) fn parse(raw: &RawPush) -> Result<PushConfig, ConfigError> {
    match raw.mode.as_deref().map(str::trim) {
        None | Some("off") => return Ok(PushConfig::Off),
        Some("direct") => {}
        Some(_) => {
            return Err(ConfigError::Invalid(
                "push.mode must be `off` or `direct`".to_owned(),
            ));
        }
    }
    let key_file = raw
        .key_file
        .clone()
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| {
            ConfigError::Invalid("push.key_file is required when push.mode is `direct`".to_owned())
        })?;
    let key_id = required(raw.key_id.as_deref(), "key_id")?;
    if !hail_push::is_apple_id(&key_id) {
        return Err(ConfigError::Invalid(
            "push.key_id must be the 10 uppercase letters and digits of the APNs key ID".to_owned(),
        ));
    }
    let team_id = required(raw.team_id.as_deref(), "team_id")?;
    if !hail_push::is_apple_id(&team_id) {
        return Err(ConfigError::Invalid(
            "push.team_id must be the 10 uppercase letters and digits of the Apple team ID"
                .to_owned(),
        ));
    }
    let topic = required(raw.topic.as_deref(), "topic")?;
    if !hail_push::is_topic(&topic) {
        return Err(ConfigError::Invalid(
            "push.topic must be the app's bundle ID, such as dev.globalart.hail, without the .voip suffix"
                .to_owned(),
        ));
    }
    let base_url = raw
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            hail_push::Endpoints::single(value)
                .map(|_| value.to_owned())
                .map_err(|_| {
                    ConfigError::Invalid(
                        "push.base_url must be an http or https URL with a host and without credentials, query or fragment"
                            .to_owned(),
                    )
                })
        })
        .transpose()?;
    Ok(PushConfig::Direct(DirectPush {
        key_file,
        key_id,
        team_id,
        topic,
        base_url,
    }))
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

    const DIRECT: &[(&str, &str)] = &[
        (MODE_ENV, "direct"),
        (KEY_FILE_ENV, "/run/secrets/apns.p8"),
        (KEY_ID_ENV, "ABC123DEFG"),
        (TEAM_ID_ENV, "TEAM456789"),
        (TOPIC_ENV, "dev.globalart.hail"),
    ];

    #[test]
    fn push_is_off_unless_direct_mode_is_configured() {
        assert_eq!(parse(&RawPush::default()).unwrap(), PushConfig::Off);
        assert_eq!(
            parse(&from_env(&env(&[(MODE_ENV, "off")]))).unwrap(),
            PushConfig::Off
        );
        let file: RawPush = toml::from_str(
            "mode = \"direct\"\nkey_file = \"/etc/hail/apns.p8\"\nkey_id = \"ABC123DEFG\"\nteam_id = \"TEAM456789\"\ntopic = \"dev.globalart.hail\"\n",
        )
        .unwrap();
        let raw = file.overlay(from_env(&env(&[(BASE_URL_ENV, "http://127.0.0.1:2197")])));
        assert_eq!(
            parse(&raw).unwrap(),
            PushConfig::Direct(DirectPush {
                key_file: PathBuf::from("/etc/hail/apns.p8"),
                key_id: "ABC123DEFG".to_owned(),
                team_id: "TEAM456789".to_owned(),
                topic: "dev.globalart.hail".to_owned(),
                base_url: Some("http://127.0.0.1:2197".to_owned()),
            })
        );
        let all = env(DIRECT);
        assert!(super::super::unknown_env_keys(&all).is_empty());
    }

    #[test]
    fn direct_mode_needs_valid_ids_topic_and_key_file() {
        let invalid = [
            (MODE_ENV, "relay", "push.mode"),
            (KEY_FILE_ENV, "", "push.key_file"),
            (KEY_ID_ENV, "abc123defg", "push.key_id"),
            (TEAM_ID_ENV, "TEAM", "push.team_id"),
            (TOPIC_ENV, "dev.globalart.hail.voip", "push.topic"),
            (TOPIC_ENV, "", "push.topic"),
            (BASE_URL_ENV, "ftp://fake", "push.base_url"),
        ];
        for (key, value, message) in invalid {
            let mut pairs = env(DIRECT);
            pairs.insert(key.to_owned(), value.to_owned());
            let error = parse(&from_env(&pairs)).unwrap_err().to_string();
            assert!(error.contains(message), "{key}={value}: {error}");
        }
        assert!(toml::from_str::<RawPush>("key = \"x\"\n").is_err());
    }
}
