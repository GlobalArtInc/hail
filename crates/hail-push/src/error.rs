use std::fmt;

use crate::token::SigningFailed;

const MAX_REASON_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason(String);

impl Reason {
    pub fn new(text: &str) -> Option<Reason> {
        let valid = !text.is_empty()
            && text.len() <= MAX_REASON_CHARS
            && text.bytes().all(|byte| byte.is_ascii_alphabetic());
        valid.then(|| Reason(text.to_owned()))
    }

    pub(crate) fn from_body(body: &[u8]) -> Option<Reason> {
        let value: serde_json::Value = serde_json::from_slice(body).ok()?;
        Reason::new(value.get("reason")?.as_str()?)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn suffix(reason: &Option<Reason>) -> String {
    reason
        .as_ref()
        .map(|reason| format!(" ({reason})"))
        .unwrap_or_default()
}

#[derive(Debug, thiserror::Error)]
pub enum PushError {
    #[error("APNs refused the device token with status {status}{}", suffix(.reason))]
    InvalidHandle { status: u16, reason: Option<Reason> },
    #[error("APNs answered status {status}{} again after one retry", suffix(.reason))]
    Unavailable { status: u16, reason: Option<Reason> },
    #[error("APNs refused the push with status {status}{}", suffix(.reason))]
    Refused { status: u16, reason: Option<Reason> },
    #[error("cannot reach APNs: {0}")]
    Transport(String),
    #[error(transparent)]
    Signing(#[from] SigningFailed),
}

impl PushError {
    pub fn invalidates_handle(&self) -> bool {
        matches!(self, PushError::InvalidHandle { .. })
    }

    pub fn code(&self) -> &'static str {
        match self {
            PushError::InvalidHandle { .. } => "invalid_token",
            PushError::Unavailable { .. } => "unavailable",
            PushError::Refused { .. } => "refused",
            PushError::Transport(_) => "transport",
            PushError::Signing(_) => "signing",
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            PushError::InvalidHandle { status, .. }
            | PushError::Unavailable { status, .. }
            | PushError::Refused { status, .. } => Some(*status),
            PushError::Transport(_) | PushError::Signing(_) => None,
        }
    }

    pub fn reason(&self) -> Option<&Reason> {
        match self {
            PushError::InvalidHandle { reason, .. }
            | PushError::Unavailable { reason, .. }
            | PushError::Refused { reason, .. } => reason.as_ref(),
            PushError::Transport(_) | PushError::Signing(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_short_alphabetic_reasons_are_kept() {
        assert_eq!(
            Reason::from_body(br#"{"reason":"BadDeviceToken"}"#).map(|r| r.to_string()),
            Some("BadDeviceToken".to_owned())
        );
        for body in [
            &br#"{"reason":"Bad Device"}"#[..],
            br#"{"reason":"0123"}"#,
            br#"{"reason":""}"#,
            br#"{"reason":12}"#,
            br#"{"other":"BadDeviceToken"}"#,
            b"not json",
        ] {
            assert_eq!(Reason::from_body(body), None, "{body:?}");
        }
        assert_eq!(Reason::new(&"A".repeat(65)), None);
    }
}
