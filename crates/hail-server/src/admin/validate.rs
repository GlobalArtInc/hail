use hail_proto::Secret;
use hail_proto::admin::UserAttributes;
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde_json::Value;
use uuid::Uuid;

use crate::passwords::{PasswordPolicy, PolicyViolation, normalize_password, normalize_username};

pub const MAX_EMAIL_BYTES: usize = 254;
pub const MAX_NAME_CHARS: usize = 200;
pub const MAX_GROUP_NAME_CHARS: usize = 100;
pub const MAX_EXTENSION_CHARS: usize = 32;
pub const MAX_GROUPS_PER_REQUEST: usize = 100;

pub struct Errors(Vec<FieldError>);

impl Errors {
    pub fn new() -> Errors {
        Errors(Vec::new())
    }

    pub fn take<T>(&mut self, result: Result<T, FieldError>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.0.push(error);
                None
            }
        }
    }

    pub fn finish(self) -> Result<(), Vec<FieldError>> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(self.0)
        }
    }
}

fn plain_text(field: &str, value: &str, limit: usize) -> Result<String, FieldError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(FieldError::new(field, FieldErrorCode::Required));
    }
    if trimmed.chars().count() > limit {
        return Err(FieldError::new(field, FieldErrorCode::TooLong));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(FieldError::new(field, FieldErrorCode::Invalid));
    }
    Ok(trimmed.to_owned())
}

pub fn display_name(value: &str) -> Result<String, FieldError> {
    plain_text("display_name", value, MAX_NAME_CHARS)
}

pub fn group_name(value: &str) -> Result<String, FieldError> {
    plain_text("name", value, MAX_GROUP_NAME_CHARS)
}

pub fn email(value: &str) -> Result<String, FieldError> {
    let field = "email";
    let normalized = normalize_username(value);
    if normalized.is_empty() {
        return Err(FieldError::new(field, FieldErrorCode::Required));
    }
    if normalized.len() > MAX_EMAIL_BYTES {
        return Err(FieldError::new(field, FieldErrorCode::TooLong));
    }
    let well_formed = match normalized.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !normalized
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
        }
        None => false,
    };
    if well_formed {
        Ok(normalized)
    } else {
        Err(FieldError::new(field, FieldErrorCode::Invalid))
    }
}

pub fn extension(attributes: &UserAttributes) -> Result<Option<String>, FieldError> {
    let field = "attributes.extension";
    let Some(value) = attributes.extension.as_deref() else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_EXTENSION_CHARS {
        return Err(FieldError::new(field, FieldErrorCode::TooLong));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(FieldError::new(field, FieldErrorCode::Invalid));
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn with_extension(attributes: &Value, extension: Option<&str>) -> Value {
    let mut object = attributes.as_object().cloned().unwrap_or_default();
    match extension {
        Some(extension) => {
            object.insert("extension".to_owned(), Value::String(extension.to_owned()));
        }
        None => {
            object.remove("extension");
        }
    }
    Value::Object(object)
}

pub fn group_ids(ids: &[String]) -> Result<Vec<(usize, Uuid)>, FieldError> {
    if ids.len() > MAX_GROUPS_PER_REQUEST {
        return Err(FieldError::new("group_ids", FieldErrorCode::TooLong));
    }
    let mut parsed: Vec<(usize, Uuid)> = Vec::with_capacity(ids.len());
    for (index, id) in ids.iter().enumerate() {
        let Ok(id) = Uuid::try_parse(id) else {
            return Err(FieldError::new(
                format!("group_ids.{index}"),
                FieldErrorCode::UnknownField,
            ));
        };
        if !parsed.iter().any(|(_, seen)| *seen == id) {
            parsed.push((index, id));
        }
    }
    Ok(parsed)
}

pub fn new_password(
    policy: &PasswordPolicy,
    value: &Secret,
    email: &str,
) -> Result<(), FieldError> {
    let field = "password.value";
    policy
        .check(&normalize_password(value.expose()), email)
        .map_err(|violation| {
            let code = match violation {
                PolicyViolation::TooShort => FieldErrorCode::TooShort,
                PolicyViolation::TooLong => FieldErrorCode::TooLong,
                PolicyViolation::Blank => FieldErrorCode::Required,
                PolicyViolation::MatchesUsername | PolicyViolation::Reused => {
                    FieldErrorCode::Invalid
                }
            };
            FieldError::new(field, code)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e_mail_addresses_need_one_at_and_a_dotted_domain() {
        assert_eq!(email("  Ada@Example.COM ").unwrap(), "ada@example.com");
        for bad in [
            "ada",
            "ada@example",
            "@example.com",
            "a@b@example.com",
            "ada@.com",
            "a da@example.com",
        ] {
            assert_eq!(
                email(bad).unwrap_err().code,
                FieldErrorCode::Invalid,
                "{bad}"
            );
        }
        assert_eq!(email("  ").unwrap_err().code, FieldErrorCode::Required);
        let long = format!("{}@example.com", "a".repeat(250));
        assert_eq!(email(&long).unwrap_err().code, FieldErrorCode::TooLong);
    }

    #[test]
    fn names_are_trimmed_required_and_bounded() {
        assert_eq!(display_name("  Ada  ").unwrap(), "Ada");
        assert_eq!(
            display_name(" ").unwrap_err().code,
            FieldErrorCode::Required
        );
        assert_eq!(
            display_name(&"x".repeat(MAX_NAME_CHARS + 1))
                .unwrap_err()
                .code,
            FieldErrorCode::TooLong
        );
        assert!(display_name(&"x".repeat(MAX_NAME_CHARS)).is_ok());
        assert_eq!(
            group_name("a\u{7}b").unwrap_err().code,
            FieldErrorCode::Invalid
        );
    }

    #[test]
    fn an_admin_set_password_follows_the_policy_without_echoing_it() {
        let policy = PasswordPolicy::default();
        let short = Secret::new("elevenchars");
        let error = new_password(&policy, &short, "ada@example.com").unwrap_err();
        assert_eq!(
            error,
            FieldError::new("password.value", FieldErrorCode::TooShort)
        );
        assert!(new_password(&policy, &Secret::new("twelve chars"), "ada@example.com").is_ok());
        assert_eq!(
            new_password(&policy, &Secret::new("ada@example.com"), "ada@example.com")
                .unwrap_err()
                .code,
            FieldErrorCode::Invalid
        );
    }

    #[test]
    fn group_ids_must_be_uuids_and_repeat_once() {
        let id = Uuid::now_v7();
        let other = Uuid::now_v7();
        assert_eq!(
            group_ids(&[id.to_string(), id.to_string(), other.to_string()]).unwrap(),
            vec![(0, id), (2, other)]
        );
        assert_eq!(
            group_ids(&["staff".to_owned()]).unwrap_err(),
            FieldError::new("group_ids.0", FieldErrorCode::UnknownField)
        );
    }
}
