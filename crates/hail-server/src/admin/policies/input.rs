use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use hail_proto::admin::{AudioCodec, PolicyKey, PolicySettings};
use hail_proto::problem::{FieldError, FieldErrorCode};
use hail_proto::profile::{AutoUpdate, ManualAccounts};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::admin::request::field_error;
use crate::profile::SESSION_LIFETIME_DAYS;

pub const OFFLINE_GRACE_DAYS: RangeInclusive<u32> = 1..=365;
pub const MAX_ACCOUNTS: RangeInclusive<u32> = 0..=100;
pub const MAX_CODECS: usize = 5;
pub const MAX_VERSIONS_CHARS: usize = 200;
pub const CODECS_KEY: &str = "codecs";
pub const DESKTOP_CODECS_LOCK: &str = "codecs.desktop";
pub const DESKTOP: &str = "desktop";
pub const AUDIO: &str = "audio";
const SETTINGS: &str = "settings";
const LOCKED_KEYS: &str = "locked_keys";

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayerDraft {
    pub settings: PolicySettings,
    pub locked: BTreeSet<PolicyKey>,
}

impl LayerDraft {
    pub fn locked_keys(&self) -> Vec<PolicyKey> {
        self.locked.iter().copied().collect()
    }
}

fn enumerated<T: DeserializeOwned>(value: &Value) -> Result<T, FieldErrorCode> {
    match value {
        Value::String(_) => T::deserialize(value).map_err(|_| FieldErrorCode::Invalid),
        _ => Err(FieldErrorCode::Invalid),
    }
}

fn whole(value: &Value, range: &RangeInclusive<u32>) -> Result<u32, FieldErrorCode> {
    let Value::Number(number) = value else {
        return Err(FieldErrorCode::Invalid);
    };
    number
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| range.contains(value))
        .ok_or(FieldErrorCode::OutOfRange)
}

fn boolean(value: &Value) -> Result<bool, FieldErrorCode> {
    value.as_bool().ok_or(FieldErrorCode::Invalid)
}

fn version_bound(part: &str) -> bool {
    let part = part.trim();
    let rest = [">=", "<=", ">", "<", "="]
        .iter()
        .find_map(|operator| part.strip_prefix(operator))
        .unwrap_or(part)
        .trim_start();
    let numbers: Vec<&str> = rest.split('.').collect();
    (1..=3).contains(&numbers.len())
        && numbers
            .iter()
            .all(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
}

pub fn version_range(value: &Value) -> Result<String, FieldErrorCode> {
    let Value::String(text) = value else {
        return Err(FieldErrorCode::Invalid);
    };
    if text.chars().count() > MAX_VERSIONS_CHARS {
        return Err(FieldErrorCode::TooLong);
    }
    if text.split(',').all(version_bound) {
        Ok(text.clone())
    } else {
        Err(FieldErrorCode::Invalid)
    }
}

pub fn codec_list(value: &Value) -> Result<Vec<AudioCodec>, Vec<(Option<usize>, FieldErrorCode)>> {
    let Value::Array(items) = value else {
        return Err(vec![(None, FieldErrorCode::Invalid)]);
    };
    if items.len() > MAX_CODECS {
        return Err(vec![(None, FieldErrorCode::TooLong)]);
    }
    let mut codecs = Vec::with_capacity(items.len());
    let mut errors = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match enumerated::<AudioCodec>(item) {
            Ok(codec) if !codecs.contains(&codec) => codecs.push(codec),
            _ => errors.push((Some(index), FieldErrorCode::Invalid)),
        }
    }
    if errors.is_empty() {
        Ok(codecs)
    } else {
        Err(errors)
    }
}

fn set_value(
    settings: &mut PolicySettings,
    key: PolicyKey,
    value: &Value,
) -> Result<(), Vec<(Option<usize>, FieldErrorCode)>> {
    let one = |code: FieldErrorCode| vec![(None, code)];
    match key {
        PolicyKey::ManualAccounts => {
            settings.manual_accounts = Some(enumerated::<ManualAccounts>(value).map_err(one)?)
        }
        PolicyKey::SrtpRequired => settings.srtp_required = Some(boolean(value).map_err(one)?),
        PolicyKey::OfflineGraceDays => {
            settings.offline_grace_days = Some(whole(value, &OFFLINE_GRACE_DAYS).map_err(one)?)
        }
        PolicyKey::DesktopAudioCodecs => settings.desktop_audio_codecs = Some(codec_list(value)?),
        PolicyKey::MaxAccounts => {
            settings.max_accounts = Some(whole(value, &MAX_ACCOUNTS).map_err(one)?)
        }
        PolicyKey::AutoUpdate => {
            settings.auto_update = Some(enumerated::<AutoUpdate>(value).map_err(one)?)
        }
        PolicyKey::AllowedVersions => {
            settings.allowed_versions = Some(version_range(value).map_err(one)?)
        }
        PolicyKey::SessionLifetimeDays => {
            settings.session_lifetime_days =
                Some(whole(value, &SESSION_LIFETIME_DAYS).map_err(one)?)
        }
    }
    Ok(())
}

fn parse_settings(value: Option<&Value>, errors: &mut Vec<FieldError>) -> PolicySettings {
    let mut settings = PolicySettings::default();
    let Some(value) = value else {
        errors.push(field_error(SETTINGS, FieldErrorCode::Required));
        return settings;
    };
    let Value::Object(entries) = value else {
        errors.push(field_error(SETTINGS, FieldErrorCode::Invalid));
        return settings;
    };
    for (name, value) in entries {
        let path = format!("{SETTINGS}.{name}");
        let Some(key) = PolicyKey::parse(name) else {
            errors.push(field_error(path, FieldErrorCode::UnknownField));
            continue;
        };
        if value.is_null() {
            continue;
        }
        if let Err(found) = set_value(&mut settings, key, value) {
            for (index, code) in found {
                let field = match index {
                    Some(index) => format!("{path}.{index}"),
                    None => path.clone(),
                };
                errors.push(field_error(field, code));
            }
        }
    }
    settings
}

fn parse_locks(value: Option<&Value>, errors: &mut Vec<FieldError>) -> BTreeSet<PolicyKey> {
    let mut locked = BTreeSet::new();
    let Some(value) = value else {
        errors.push(field_error(LOCKED_KEYS, FieldErrorCode::Required));
        return locked;
    };
    let Value::Array(items) = value else {
        errors.push(field_error(LOCKED_KEYS, FieldErrorCode::Invalid));
        return locked;
    };
    for (index, item) in items.iter().enumerate() {
        let field = format!("{LOCKED_KEYS}.{index}");
        match item.as_str() {
            Some(name) => match PolicyKey::parse(name) {
                Some(key) => {
                    locked.insert(key);
                }
                None => errors.push(field_error(field, FieldErrorCode::UnknownField)),
            },
            None => errors.push(field_error(field, FieldErrorCode::Invalid)),
        }
    }
    if locked.contains(&PolicyKey::AutoUpdate) {
        locked.insert(PolicyKey::AllowedVersions);
    }
    locked
}

pub fn parse_layer(body: &Map<String, Value>) -> Result<LayerDraft, Vec<FieldError>> {
    let mut errors = Vec::new();
    for name in body.keys() {
        if name != SETTINGS && name != LOCKED_KEYS {
            errors.push(field_error(name.clone(), FieldErrorCode::UnknownField));
        }
    }
    let settings = parse_settings(body.get(SETTINGS), &mut errors);
    let locked = parse_locks(body.get(LOCKED_KEYS), &mut errors);
    if errors.is_empty() {
        Ok(LayerDraft { settings, locked })
    } else {
        Err(errors)
    }
}

pub fn to_stored(draft: &LayerDraft) -> (Value, Vec<String>) {
    let mut map = Map::new();
    let settings = &draft.settings;
    let flat = [
        (PolicyKey::ManualAccounts, json!(settings.manual_accounts)),
        (PolicyKey::SrtpRequired, json!(settings.srtp_required)),
        (
            PolicyKey::OfflineGraceDays,
            json!(settings.offline_grace_days),
        ),
        (PolicyKey::MaxAccounts, json!(settings.max_accounts)),
        (PolicyKey::AutoUpdate, json!(settings.auto_update)),
        (PolicyKey::AllowedVersions, json!(settings.allowed_versions)),
        (
            PolicyKey::SessionLifetimeDays,
            json!(settings.session_lifetime_days),
        ),
    ];
    for (key, value) in flat {
        if !value.is_null() {
            map.insert(key.as_str().to_owned(), value);
        }
    }
    if let Some(codecs) = &settings.desktop_audio_codecs {
        map.insert(CODECS_KEY.to_owned(), json!({ DESKTOP: { AUDIO: codecs } }));
    }
    let locks = draft
        .locked
        .iter()
        .map(|key| match key {
            PolicyKey::DesktopAudioCodecs => DESKTOP_CODECS_LOCK.to_owned(),
            other => other.as_str().to_owned(),
        })
        .collect();
    (Value::Object(map), locks)
}

pub fn stored_desktop_codecs(settings: &Value) -> Option<&Value> {
    settings.get(CODECS_KEY)?.get(DESKTOP)?.get(AUDIO)
}

pub fn read_stored(key: PolicyKey, settings: &Value) -> Option<Value> {
    match key {
        PolicyKey::DesktopAudioCodecs => stored_desktop_codecs(settings).cloned(),
        other => settings.get(other.as_str()).cloned(),
    }
}

pub fn from_stored(settings: &Value, locked_keys: &[String]) -> LayerDraft {
    let mut draft = LayerDraft::default();
    for key in PolicyKey::ALL {
        let Some(value) = read_stored(key, settings).filter(|value| !value.is_null()) else {
            continue;
        };
        if set_value(&mut draft.settings, key, &value).is_err() {
            tracing::warn!(
                key = key.as_str(),
                "a stored policy value is invalid and is not shown"
            );
        }
    }
    for name in locked_keys {
        let key = match name.as_str() {
            CODECS_KEY | DESKTOP_CODECS_LOCK => Some(PolicyKey::DesktopAudioCodecs),
            other => PolicyKey::parse(other),
        };
        if let Some(key) = key {
            draft.locked.insert(key);
        }
    }
    draft
}

pub fn value_of(settings: &PolicySettings, key: PolicyKey) -> Value {
    match key {
        PolicyKey::ManualAccounts => json!(settings.manual_accounts),
        PolicyKey::SrtpRequired => json!(settings.srtp_required),
        PolicyKey::OfflineGraceDays => json!(settings.offline_grace_days),
        PolicyKey::DesktopAudioCodecs => json!(settings.desktop_audio_codecs),
        PolicyKey::MaxAccounts => json!(settings.max_accounts),
        PolicyKey::AutoUpdate => json!(settings.auto_update),
        PolicyKey::AllowedVersions => json!(settings.allowed_versions),
        PolicyKey::SessionLifetimeDays => json!(settings.session_lifetime_days),
    }
}

pub fn parse_value<T: DeserializeOwned>(key: PolicyKey, value: &Value) -> Option<T> {
    let mut settings = PolicySettings::default();
    set_value(&mut settings, key, value).ok()?;
    serde_json::from_value(value_of(&settings, key)).ok()
}
