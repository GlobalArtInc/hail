use hail_proto::Secret;
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::problem::Problem;
use super::wire::has_control;

pub struct Item {
    pub field: String,
    pub text: Result<String, FieldErrorCode>,
}

fn item_text(text: &str, max_chars: usize) -> Result<String, FieldErrorCode> {
    let trimmed = text.trim();
    if trimmed.chars().count() > max_chars {
        Err(FieldErrorCode::TooLong)
    } else if has_control(trimmed) {
        Err(FieldErrorCode::Invalid)
    } else {
        Ok(trimmed.to_owned())
    }
}

pub struct Fields {
    prefix: String,
    map: Map<String, Value>,
    errors: Vec<FieldError>,
}

impl Fields {
    pub fn new(map: Map<String, Value>) -> Fields {
        Fields {
            prefix: String::new(),
            map,
            errors: Vec::new(),
        }
    }

    pub fn path(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }

    pub fn fail(&mut self, name: &str, code: FieldErrorCode) {
        let field = self.path(name);
        self.errors.push(FieldError::new(field, code));
    }

    fn present(&mut self, name: &str) -> Option<Value> {
        let value = self.map.remove(name);
        if value.is_none() {
            self.fail(name, FieldErrorCode::Required);
        }
        value
    }

    pub fn has(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }

    pub fn text(&mut self, name: &str, max_chars: usize) -> Option<String> {
        match self.present(name)? {
            Value::String(text) => self.checked_text(name, text, max_chars),
            _ => {
                self.fail(name, FieldErrorCode::Invalid);
                None
            }
        }
    }

    pub fn nullable_text(&mut self, name: &str, max_chars: usize) -> Option<Option<String>> {
        match self.present(name)? {
            Value::Null => Some(None),
            Value::String(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Some(None);
                }
                let trimmed = trimmed.to_owned();
                self.checked_text(name, trimmed, max_chars).map(Some)
            }
            _ => {
                self.fail(name, FieldErrorCode::Invalid);
                None
            }
        }
    }

    fn checked_text(&mut self, name: &str, text: String, max_chars: usize) -> Option<String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.fail(name, FieldErrorCode::Required);
            return None;
        }
        if trimmed.chars().count() > max_chars {
            self.fail(name, FieldErrorCode::TooLong);
            return None;
        }
        if has_control(trimmed) {
            self.fail(name, FieldErrorCode::Invalid);
            return None;
        }
        Some(trimmed.to_owned())
    }

    pub fn secret(
        &mut self,
        name: &str,
        max_bytes: usize,
        required: bool,
    ) -> Option<Option<Secret>> {
        let Some(value) = self.map.remove(name) else {
            if required {
                self.fail(name, FieldErrorCode::Required);
                return None;
            }
            return Some(None);
        };
        let Value::String(text) = value else {
            self.fail(name, FieldErrorCode::Invalid);
            return None;
        };
        let secret = Secret::new(text);
        let code = if secret.expose().is_empty() {
            FieldErrorCode::Required
        } else if secret.expose().len() > max_bytes {
            FieldErrorCode::TooLong
        } else if has_control(secret.expose()) {
            FieldErrorCode::Invalid
        } else {
            return Some(Some(secret));
        };
        self.fail(name, code);
        None
    }

    pub fn boolean(&mut self, name: &str) -> Option<bool> {
        match self.present(name)? {
            Value::Bool(value) => Some(value),
            _ => {
                self.fail(name, FieldErrorCode::Invalid);
                None
            }
        }
    }

    pub fn integer(&mut self, name: &str, min: i64, max: i64) -> Option<i64> {
        let value = self.present(name)?;
        self.ranged(name, &value, min, max)
    }

    pub fn nullable_integer(&mut self, name: &str, min: i64, max: i64) -> Option<Option<i64>> {
        match self.present(name)? {
            Value::Null => Some(None),
            value => self.ranged(name, &value, min, max).map(Some),
        }
    }

    pub fn optional_integer(&mut self, name: &str, min: i64, max: i64) -> Option<Option<i64>> {
        if !self.has(name) {
            return Some(None);
        }
        self.integer(name, min, max).map(Some)
    }

    fn ranged(&mut self, name: &str, value: &Value, min: i64, max: i64) -> Option<i64> {
        let Some(number) = value.as_i64() else {
            let code = if value.is_number() {
                FieldErrorCode::OutOfRange
            } else {
                FieldErrorCode::Invalid
            };
            self.fail(name, code);
            return None;
        };
        if number < min || number > max {
            self.fail(name, FieldErrorCode::OutOfRange);
            return None;
        }
        Some(number)
    }

    pub fn choice<T: DeserializeOwned>(&mut self, name: &str) -> Option<T> {
        let value = self.present(name)?;
        match serde_json::from_value(value) {
            Ok(choice) => Some(choice),
            Err(_) => {
                self.fail(name, FieldErrorCode::Invalid);
                None
            }
        }
    }

    pub fn texts(&mut self, name: &str, max_items: usize, max_chars: usize) -> Option<Vec<Item>> {
        let Value::Array(items) = self.present(name)? else {
            self.fail(name, FieldErrorCode::Invalid);
            return None;
        };
        if items.len() > max_items {
            self.fail(name, FieldErrorCode::TooLong);
            return None;
        }
        let items = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| Item {
                field: format!("{name}.{index}"),
                text: match item {
                    Value::String(text) => item_text(&text, max_chars),
                    _ => Err(FieldErrorCode::Invalid),
                },
            })
            .collect();
        Some(items)
    }

    pub fn object(&mut self, name: &str) -> Option<Fields> {
        match self.present(name)? {
            Value::Object(map) => Some(Fields {
                prefix: format!("{}{name}.", self.prefix),
                map,
                errors: Vec::new(),
            }),
            _ => {
                self.fail(name, FieldErrorCode::Invalid);
                None
            }
        }
    }

    pub fn absorb(&mut self, child: Fields) {
        let errors = child.into_errors();
        self.errors.extend(errors);
    }

    pub fn into_errors(mut self) -> Vec<FieldError> {
        let mut unknown: Vec<String> = self.map.keys().cloned().collect();
        unknown.sort();
        for name in unknown {
            self.fail(&name, FieldErrorCode::UnknownField);
        }
        self.map.clear();
        self.errors
    }

    pub fn finish<'a, T>(self, value: Option<T>) -> Result<T, Problem<'a>> {
        let errors = self.into_errors();
        match value {
            Some(value) if errors.is_empty() => Ok(value),
            _ => Err(Problem::validation(errors)),
        }
    }
}
