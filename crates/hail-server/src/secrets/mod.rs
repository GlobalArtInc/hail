pub mod command;
mod envelope;
mod key;
mod pg;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::store::{OrgScope, StoreError};

pub(crate) use key::shared_mode;
pub use key::{Kek, KekId, KeyError, Keyring, generate_key_file};
pub use pg::{KekUsage, PgSecretStore, ROTATE_LOCK, RotateReport};

pub const MAX_PLAINTEXT_BYTES: usize = 64 * 1024;
pub const MAX_PURPOSE_CHARS: usize = 64;
pub const PURPOSE_SIP_ACCOUNT: &str = "sip_account";
pub const PURPOSE_SIGNING_KEY: &str = "signing_key";
pub const PURPOSE_SIGNIN_FAILURE_KEY: &str = "signin_failure_key";

pub type SecretFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SecretError>> + Send + 'a>>;

pub trait SecretStore: Send + Sync {
    fn put<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, SecretRef>;

    fn get<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>>;

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()>;

    fn delete<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, ()>;
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the secret was not found")]
    NotFound,
    #[error(
        "the secret failed authentication: it was altered, moved to another record or wrapped by another key"
    )]
    Authentication,
    #[error("no key encryption key is configured for {}", join_ids(.kek_ids))]
    KeyUnavailable { kek_ids: Vec<KekId> },
    #[error("{} stored secrets cannot be opened: {}", .rows.len(), join_rows(.rows))]
    FailedRows { rows: Vec<FailedRow> },
    #[error(
        "the secret purpose must be 1 to {MAX_PURPOSE_CHARS} characters from a-z, 0-9, `_`, `.` and `-`"
    )]
    InvalidPurpose,
    #[error("the secret is larger than {MAX_PLAINTEXT_BYTES} bytes")]
    TooLarge,
    #[error("the operating system random number generator failed")]
    Random,
    #[error("stored secret data in {0} is malformed")]
    Malformed(&'static str),
    #[error("the secret store cannot use the database")]
    Database(#[source] StoreError),
}

impl SecretError {
    pub(crate) fn start_context(&self) -> &'static str {
        match self {
            SecretError::Database(_) => {
                "cannot check the key encryption keys against the stored secrets"
            }
            SecretError::FailedRows { .. } => "some stored secrets cannot be opened",
            _ => "the configured key encryption keys cannot open the stored secrets",
        }
    }
}

impl From<sqlx::Error> for SecretError {
    fn from(error: sqlx::Error) -> SecretError {
        SecretError::Database(StoreError::from(error))
    }
}

fn join_ids(ids: &[KekId]) -> String {
    ids.iter().map(KekId::as_str).collect::<Vec<_>>().join(", ")
}

fn join_rows(rows: &[FailedRow]) -> String {
    rows.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RowProblem {
    #[error(
        "its data does not authenticate although key encryption key {0} is configured; the row is damaged or was copied from another record"
    )]
    Damaged(KekId),
    #[error("it is wrapped by key encryption key {0}, which is not configured")]
    KeyUnavailable(KekId),
    #[error("its {0} column is malformed")]
    Malformed(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("secret {org_id}/{secret_id}: {problem}")]
pub struct FailedRow {
    pub org_id: Uuid,
    pub secret_id: Uuid,
    pub problem: RowProblem,
}

fn check_purpose(purpose: &str) -> Result<(), SecretError> {
    let valid = !purpose.is_empty()
        && purpose.len() <= MAX_PURPOSE_CHARS
        && purpose.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-')
        });
    if valid {
        Ok(())
    } else {
        Err(SecretError::InvalidPurpose)
    }
}

fn check_size(plaintext: &[u8]) -> Result<(), SecretError> {
    if plaintext.len() > MAX_PLAINTEXT_BYTES {
        return Err(SecretError::TooLarge);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SecretRef(Uuid);

impl SecretRef {
    pub fn as_uuid(&self) -> Uuid {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a secret reference must be a hyphenated UUID")]
pub struct InvalidSecretRef;

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.hyphenated(), f)
    }
}

impl FromStr for SecretRef {
    type Err = InvalidSecretRef;

    fn from_str(text: &str) -> Result<SecretRef, InvalidSecretRef> {
        if text.len() != uuid::fmt::Hyphenated::LENGTH {
            return Err(InvalidSecretRef);
        }
        Uuid::try_parse(text)
            .map(SecretRef)
            .map_err(|_| InvalidSecretRef)
    }
}

impl Serialize for SecretRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for SecretRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<SecretRef, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse()
            .map_err(|_| de::Error::custom("a secret reference must be a hyphenated UUID"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_round_trip_as_hyphenated_uuid_strings_only() {
        let reference = SecretRef(Uuid::now_v7());
        let text = reference.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(text.parse::<SecretRef>().unwrap(), reference);
        let json = serde_json::to_string(&reference).unwrap();
        assert_eq!(json, format!("\"{text}\""));
        assert_eq!(serde_json::from_str::<SecretRef>(&json).unwrap(), reference);
        let simple = reference.as_uuid().simple().to_string();
        let braced = reference.as_uuid().braced().to_string();
        for bad in [simple.as_str(), braced.as_str(), "", "not-a-uuid"] {
            assert_eq!(bad.parse::<SecretRef>(), Err(InvalidSecretRef), "{bad}");
        }
        assert!(serde_json::from_str::<SecretRef>("42").is_err());
    }

    #[test]
    fn purposes_are_short_lowercase_labels() {
        for good in [
            "sip_account",
            "signing_key",
            "relay.v1",
            "a",
            &"x".repeat(64),
        ] {
            assert!(check_purpose(good).is_ok(), "{good}");
        }
        for bad in ["", "Sip", "sip account", "sip\n", "é", &"x".repeat(65)] {
            assert!(
                matches!(check_purpose(bad), Err(SecretError::InvalidPurpose)),
                "{bad}"
            );
        }
    }

    #[test]
    fn plaintext_size_is_limited() {
        assert!(check_size(&vec![0; MAX_PLAINTEXT_BYTES]).is_ok());
        assert!(matches!(
            check_size(&vec![0; MAX_PLAINTEXT_BYTES + 1]),
            Err(SecretError::TooLarge)
        ));
    }
}
