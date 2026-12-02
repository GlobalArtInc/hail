use crate::passwords::{PasswordPolicy, PolicyViolation};

pub const USERNAME_LABEL: &str = "Email";
pub const PASSWORD_LABEL: &str = "Password";
pub const NEW_PASSWORD_LABEL: &str = "New password";
pub const CONFIRM_PASSWORD_LABEL: &str = "Repeat the new password";
pub const CHANGE_PASSWORD_MESSAGE: &str = "Choose a new password to continue.";
pub const INVALID_CREDENTIALS: &str = "The email or password is incorrect.";
pub const PASSWORD_MISMATCH: &str = "The new passwords do not match.";

pub fn policy(violation: PolicyViolation, policy: &PasswordPolicy) -> String {
    match violation {
        PolicyViolation::TooLong => format!(
            "The password must be at most {} bytes long.",
            policy.max_bytes
        ),
        PolicyViolation::Blank => "The password must not be empty or only spaces.".to_owned(),
        PolicyViolation::TooShort => format!(
            "The password must be at least {} characters long.",
            policy.min_chars
        ),
        PolicyViolation::MatchesUsername => {
            "The password must differ from the user name.".to_owned()
        }
        PolicyViolation::Reused => "The new password must differ from the current one.".to_owned(),
    }
}
