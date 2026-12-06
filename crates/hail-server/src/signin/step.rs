use std::collections::BTreeSet;

use hail_proto::Secret;
use hail_proto::auth::{ChallengeField, ChallengeStep, FieldKind, StepError, validate_field_name};

use super::text;
use crate::i18n::{CatalogError, Key, Locale, render};
use crate::passwords::{PasswordPolicy, PolicyViolation};

const INVALID_CREDENTIALS: &str = "invalid_credentials";
const PASSWORD_MISMATCH: &str = "password_mismatch";
const PASSWORD_POLICY: &str = "password_policy";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Text,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub kind: InputKind,
    pub label: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepSpec {
    pub id: &'static str,
    pub fields: &'static [FieldSpec],
    pub message: Option<Key>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepSpecError {
    #[error("step id `{0}` must match ^[a-z][a-z0-9_]{{0,63}}$")]
    InvalidStep(String),
    #[error("step `{step}` has an invalid field: {reason}")]
    InvalidField { step: String, reason: String },
    #[error("step `{0}` is described twice or lists a field twice")]
    Duplicate(String),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
}

fn is_step_id(id: &str) -> bool {
    let mut chars = id.chars();
    id.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl StepSpec {
    pub fn validate(&self) -> Result<(), StepSpecError> {
        if !is_step_id(self.id) {
            return Err(StepSpecError::InvalidStep(self.id.to_owned()));
        }
        let mut names = BTreeSet::new();
        for field in self.fields {
            validate_field_name(field.name).map_err(|error| StepSpecError::InvalidField {
                step: self.id.to_owned(),
                reason: error.to_string(),
            })?;
            if !names.insert(field.name) {
                return Err(StepSpecError::Duplicate(self.id.to_owned()));
            }
        }
        Ok(())
    }

    pub fn render(
        &self,
        auth_session: Secret,
        failure: Option<StepFailure>,
        locale: Locale,
    ) -> ChallengeStep {
        ChallengeStep {
            auth_session,
            step: self.id.to_owned(),
            fields: self
                .fields
                .iter()
                .map(|field| ChallengeField {
                    name: field.name.to_owned(),
                    kind: match field.kind {
                        InputKind::Text => FieldKind::Text,
                        InputKind::Secret => FieldKind::Secret,
                    },
                    label: render(locale, field.label, &[]),
                    required: true,
                    options: None,
                })
                .collect(),
            message: self.message.map(|key| render(locale, key, &[])),
            error: failure.map(|failure| StepError {
                code: failure.code.to_owned(),
                message: failure.message(locale),
            }),
        }
    }
}

pub fn validate_steps(steps: &[StepSpec]) -> Result<(), StepSpecError> {
    let mut ids = BTreeSet::new();
    for step in steps {
        step.validate()?;
        if !ids.insert(step.id) {
            return Err(StepSpecError::Duplicate(step.id.to_owned()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepFailure {
    pub code: &'static str,
    key: Key,
    params: Vec<(&'static str, String)>,
}

impl StepFailure {
    pub fn invalid_credentials() -> StepFailure {
        StepFailure {
            code: INVALID_CREDENTIALS,
            key: Key::ErrorInvalidCredentials,
            params: Vec::new(),
        }
    }

    pub fn password_mismatch() -> StepFailure {
        StepFailure {
            code: PASSWORD_MISMATCH,
            key: Key::ErrorPasswordMismatch,
            params: Vec::new(),
        }
    }

    pub fn password_policy(violation: PolicyViolation, policy: &PasswordPolicy) -> StepFailure {
        StepFailure {
            code: PASSWORD_POLICY,
            key: text::policy_key(violation),
            params: text::policy_params(violation, policy),
        }
    }

    pub fn message(&self, locale: Locale) -> String {
        let params: Vec<(&str, &str)> = self
            .params
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        render(locale, self.key, &params)
    }
}

#[cfg(test)]
impl StepFailure {
    pub(crate) fn with_params(key: Key, params: Vec<(&'static str, String)>) -> StepFailure {
        StepFailure {
            code: PASSWORD_POLICY,
            key,
            params,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signin::{CHANGE_PASSWORD, CREDENTIALS, PASSWORD_STEPS};

    const RESERVED: StepSpec = StepSpec {
        id: "credentials",
        fields: &[FieldSpec {
            name: "client_id",
            kind: InputKind::Text,
            label: Key::FieldUsername,
        }],
        message: None,
    };

    const REPEATED: StepSpec = StepSpec {
        id: "otp",
        fields: &[
            FieldSpec {
                name: "code",
                kind: InputKind::Text,
                label: Key::FieldPassword,
            },
            FieldSpec {
                name: "code",
                kind: InputKind::Secret,
                label: Key::FieldPassword,
            },
        ],
        message: None,
    };

    #[test]
    fn password_steps_use_valid_unreserved_field_names() {
        validate_steps(&PASSWORD_STEPS).unwrap();
        let rendered = CREDENTIALS.render(Secret::new("session"), None, Locale::En);
        rendered.validate().unwrap();
        assert_eq!(rendered.fields[1].kind, FieldKind::Secret);
        assert!(rendered.fields.iter().all(|field| field.required));
    }

    #[test]
    fn reserved_repeated_or_malformed_names_fail_start_up_validation() {
        assert!(matches!(
            validate_steps(&[RESERVED]),
            Err(StepSpecError::InvalidField { .. })
        ));
        assert!(matches!(
            validate_steps(&[REPEATED]),
            Err(StepSpecError::Duplicate(_))
        ));
        assert!(matches!(
            validate_steps(&[CREDENTIALS, CREDENTIALS]),
            Err(StepSpecError::Duplicate(_))
        ));
        let bad_id = StepSpec {
            id: "Change-Password",
            ..CHANGE_PASSWORD
        };
        assert!(matches!(
            validate_steps(&[bad_id]),
            Err(StepSpecError::InvalidStep(_))
        ));
    }
}
