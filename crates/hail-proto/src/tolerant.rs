use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::capabilities::Capability;
use crate::error::ValidationError;

pub trait Validate {
    fn validate(&self) -> Result<(), ValidationError>;

    fn diagnose(_raw: &Value) -> UpdateReason {
        UpdateReason::Malformed
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateReason {
    Malformed,
    InvalidField { path: &'static str },
    UnknownEnumValue { field: &'static str },
    UnsupportedRequires { tokens: Vec<Capability> },
    EdgeMismatch,
}

impl fmt::Display for UpdateReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => f.write_str("the entry does not have the expected shape"),
            Self::InvalidField { path } => write!(f, "field `{path}` is missing or malformed"),
            Self::UnknownEnumValue { field } => write!(f, "field `{field}` has an unknown value"),
            Self::UnsupportedRequires { tokens } => {
                let names: Vec<&str> = tokens.iter().map(Capability::as_str).collect();
                write!(f, "requires {}", names.join(" "))
            }
            Self::EdgeMismatch => f.write_str("edge settings are inconsistent"),
        }
    }
}

impl From<ValidationError> for UpdateReason {
    fn from(error: ValidationError) -> Self {
        match error {
            ValidationError::UnknownValue(field) => Self::UnknownEnumValue { field },
            ValidationError::EdgeModeMismatch | ValidationError::EdgeNotRequired => {
                Self::EdgeMismatch
            }
            ValidationError::InvalidFieldName(_)
            | ValidationError::ReservedFieldName(_)
            | ValidationError::DuplicateFieldName(_)
            | ValidationError::ChoiceWithoutOptions(_)
            | ValidationError::OptionsOnNonChoice(_)
            | ValidationError::ExpiresAtMismatch
            | ValidationError::MissingParameter(_)
            | ValidationError::InvalidCodeChallenge
            | ValidationError::InvalidIssuer
            | ValidationError::UntrustedSource
            | ValidationError::CrossOriginEndpoint(_) => Self::Malformed,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct NeedsUpdate {
    pub id: Option<String>,
    pub label: Option<String>,
    pub reason: UpdateReason,
    pub raw: Value,
}

impl fmt::Debug for NeedsUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NeedsUpdate")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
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

pub(crate) fn value_at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |node, key| node.get(key))
}

fn text_at(value: &Value, path: &str) -> Option<String> {
    value_at(value, path)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn label_of(value: &Value) -> Option<String> {
    text_at(value, "label")
        .or_else(|| text_at(value, "sip_server.label"))
        .or_else(|| text_at(value, "sip_server.domain"))
}

pub(crate) fn fits<T: DeserializeOwned>(value: &Value) -> bool {
    T::deserialize(value).is_ok()
}

pub(crate) type Fits = fn(&Value) -> bool;

pub(crate) fn diagnose_paths(
    raw: &Value,
    enums: &[(&'static str, Fits)],
    required: &[&'static str],
) -> UpdateReason {
    if !raw.is_object() {
        return UpdateReason::Malformed;
    }
    for (path, check) in enums {
        if let Some(value) = value_at(raw, path)
            && !check(value)
        {
            return if value.is_string() {
                UpdateReason::UnknownEnumValue { field: path }
            } else {
                UpdateReason::InvalidField { path }
            };
        }
    }
    for path in required {
        if value_at(raw, path).is_none_or(Value::is_null) {
            return UpdateReason::InvalidField { path };
        }
    }
    UpdateReason::Malformed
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
    T: DeserializeOwned + Validate,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        let reason = match T::deserialize(&raw) {
            Ok(value) => match value.validate() {
                Ok(()) => return Ok(Self::Parsed(value)),
                Err(error) => UpdateReason::from(error),
            },
            Err(_) => T::diagnose(&raw),
        };
        Ok(Self::NeedsUpdate(NeedsUpdate {
            id: text_at(&raw, "id"),
            label: label_of(&raw),
            reason,
            raw,
        }))
    }
}
