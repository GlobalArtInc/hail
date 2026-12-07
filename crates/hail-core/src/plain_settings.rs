use rusqlite::OptionalExtension;

use crate::error::CoreError;
use crate::events::{CoreEvent, EventBus};
use crate::store::Store;

const MAX_KEY_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Text(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl SettingValue {
    fn kind(&self) -> &'static str {
        match self {
            SettingValue::Text(_) => "text",
            SettingValue::Int(_) => "int",
            SettingValue::Float(_) => "float",
            SettingValue::Bool(_) => "bool",
        }
    }

    fn encode(&self) -> String {
        match self {
            SettingValue::Text(value) => value.clone(),
            SettingValue::Int(value) => value.to_string(),
            SettingValue::Float(value) => value.to_string(),
            SettingValue::Bool(value) => value.to_string(),
        }
    }

    fn decode(kind: &str, raw: String) -> Option<SettingValue> {
        match kind {
            "text" => Some(SettingValue::Text(raw)),
            "int" => raw.parse().ok().map(SettingValue::Int),
            "float" => raw
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .map(SettingValue::Float),
            "bool" => raw.parse().ok().map(SettingValue::Bool),
            _ => None,
        }
    }
}

impl From<&str> for SettingValue {
    fn from(value: &str) -> Self {
        SettingValue::Text(value.to_owned())
    }
}

impl From<String> for SettingValue {
    fn from(value: String) -> Self {
        SettingValue::Text(value)
    }
}

impl From<i64> for SettingValue {
    fn from(value: i64) -> Self {
        SettingValue::Int(value)
    }
}

impl From<f64> for SettingValue {
    fn from(value: f64) -> Self {
        SettingValue::Float(value)
    }
}

impl From<bool> for SettingValue {
    fn from(value: bool) -> Self {
        SettingValue::Bool(value)
    }
}

#[derive(Clone)]
pub struct PlainSettings {
    store: Store,
    bus: EventBus,
}

impl PlainSettings {
    pub(crate) fn new(store: Store, bus: EventBus) -> PlainSettings {
        PlainSettings { store, bus }
    }

    pub async fn get(&self, key: &str) -> Result<Option<SettingValue>, CoreError> {
        validate_key(key)?;
        let owned_key = key.to_owned();
        let row = self
            .store
            .call(move |conn| {
                Ok(conn
                    .query_row(
                        "SELECT kind, value FROM settings WHERE key = ?1",
                        [&owned_key],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()?)
            })
            .await?;
        match row {
            None => Ok(None),
            Some((kind, raw)) => SettingValue::decode(&kind, raw).map(Some).ok_or_else(|| {
                CoreError::CorruptSetting {
                    key: key.to_owned(),
                }
            }),
        }
    }

    pub async fn set(&self, key: &str, value: impl Into<SettingValue>) -> Result<(), CoreError> {
        validate_key(key)?;
        let value = value.into();
        if matches!(value, SettingValue::Float(number) if !number.is_finite()) {
            return Err(CoreError::NonFiniteSetting);
        }
        let owned_key = key.to_owned();
        let bus = self.bus.clone();
        self.store
            .call(move |conn| {
                conn.execute(
                    "INSERT INTO settings (key, kind, value) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (key) DO UPDATE SET kind = excluded.kind, value = excluded.value",
                    (&owned_key, value.kind(), value.encode()),
                )?;
                bus.publish(CoreEvent::SettingsChanged { key: owned_key });
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub async fn remove(&self, key: &str) -> Result<(), CoreError> {
        validate_key(key)?;
        let owned_key = key.to_owned();
        let bus = self.bus.clone();
        self.store
            .call(move |conn| {
                let removed = conn.execute("DELETE FROM settings WHERE key = ?1", [&owned_key])?;
                if removed > 0 {
                    bus.publish(CoreEvent::SettingsChanged { key: owned_key });
                }
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub(crate) async fn snapshot(&self) -> Result<Vec<(String, Option<SettingValue>)>, CoreError> {
        let rows = self
            .store
            .call(|conn| {
                let mut statement =
                    conn.prepare("SELECT key, kind, value FROM settings ORDER BY key")?;
                let rows = statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .collect::<Result<Vec<(String, String, String)>, _>>()?;
                Ok(rows)
            })
            .await?;
        Ok(rows
            .into_iter()
            .map(|(key, kind, raw)| {
                let value = SettingValue::decode(&kind, raw);
                (key, value)
            })
            .collect())
    }

    pub async fn get_text(&self, key: &str) -> Result<Option<String>, CoreError> {
        self.get_as(key, "text", |value| match value {
            SettingValue::Text(text) => Some(text),
            _ => None,
        })
        .await
    }

    pub async fn get_int(&self, key: &str) -> Result<Option<i64>, CoreError> {
        self.get_as(key, "int", |value| match value {
            SettingValue::Int(number) => Some(number),
            _ => None,
        })
        .await
    }

    pub async fn get_float(&self, key: &str) -> Result<Option<f64>, CoreError> {
        self.get_as(key, "float", |value| match value {
            SettingValue::Float(number) => Some(number),
            _ => None,
        })
        .await
    }

    pub async fn get_bool(&self, key: &str) -> Result<Option<bool>, CoreError> {
        self.get_as(key, "bool", |value| match value {
            SettingValue::Bool(flag) => Some(flag),
            _ => None,
        })
        .await
    }

    async fn get_as<T>(
        &self,
        key: &str,
        expected: &'static str,
        pick: fn(SettingValue) -> Option<T>,
    ) -> Result<Option<T>, CoreError> {
        let Some(value) = self.get(key).await? else {
            return Ok(None);
        };
        let found = value.kind();
        match pick(value) {
            Some(picked) => Ok(Some(picked)),
            None => Err(CoreError::SettingTypeMismatch {
                key: key.to_owned(),
                expected,
                found,
            }),
        }
    }
}

fn validate_key(key: &str) -> Result<(), CoreError> {
    let valid = !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(CoreError::InvalidSettingKey)
    }
}
