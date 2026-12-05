use crate::i18n::Key;
use crate::passwords::{PasswordPolicy, PolicyViolation};

pub const MIN_PARAM: &str = "min";
pub const MAX_PARAM: &str = "max";

pub fn policy_key(violation: PolicyViolation) -> Key {
    match violation {
        PolicyViolation::TooLong => Key::PolicyTooLong,
        PolicyViolation::Blank => Key::PolicyBlank,
        PolicyViolation::TooShort => Key::PolicyTooShort,
        PolicyViolation::MatchesUsername => Key::PolicyMatchesUsername,
        PolicyViolation::Reused => Key::PolicyReused,
    }
}

pub fn policy_params(
    violation: PolicyViolation,
    policy: &PasswordPolicy,
) -> Vec<(&'static str, String)> {
    match violation {
        PolicyViolation::TooLong => vec![(MAX_PARAM, policy.max_bytes.to_string())],
        PolicyViolation::TooShort => vec![(MIN_PARAM, policy.min_chars.to_string())],
        PolicyViolation::Blank | PolicyViolation::MatchesUsername | PolicyViolation::Reused => {
            Vec::new()
        }
    }
}
