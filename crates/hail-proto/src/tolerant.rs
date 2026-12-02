use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::error::ValidationError;

pub trait Validate {
    fn validate(&self) -> Result<(), ValidationError>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct NeedsUpdate {
    pub id: Option<String>,
    pub label: Option<String>,
    pub reason: String,
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tolerant<T> {
    Parsed(T),
    NeedsUpdate(NeedsUpdate),
}

impl<T> Tolerant<T> {
    pub fn parsed(&self) -> Option<&T> {
        match self {
            Self::Parsed(value) => Some(value),
            Self::NeedsUpdate(_) => None,
        }
    }

    pub fn needs_update(&self) -> Option<&NeedsUpdate> {
        match self {
            Self::Parsed(_) => None,
            Self::NeedsUpdate(value) => Some(value),
        }
    }
}

fn text_at(value: &Value, path: &[&str]) -> Option<String> {
    path.iter()
        .try_fold(value, |node, key| node.get(key))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn label_of(value: &Value) -> Option<String> {
    text_at(value, &["label"])
        .or_else(|| text_at(value, &["sip_server", "label"]))
        .or_else(|| text_at(value, &["sip_server", "domain"]))
}

impl<T: Serialize> Serialize for Tolerant<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Parsed(value) => value.serialize(serializer),
            Self::NeedsUpdate(update) => update.raw.serialize(serializer),
        }
    }
}

impl<'de, T> Deserialize<'de> for Tolerant<T>
where
    T: serde::de::DeserializeOwned + Validate,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        let reason = match serde_json::from_value::<T>(raw.clone()) {
            Ok(value) => match value.validate() {
                Ok(()) => return Ok(Self::Parsed(value)),
                Err(error) => error.to_string(),
            },
            Err(error) => error.to_string(),
        };
        Ok(Self::NeedsUpdate(NeedsUpdate {
            id: text_at(&raw, &["id"]),
            label: label_of(&raw),
            reason,
            raw,
        }))
    }
}
