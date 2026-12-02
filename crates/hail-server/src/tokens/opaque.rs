use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::store::refresh_families::TokenHash;

pub const OPAQUE_BYTES: usize = 32;
pub const OPAQUE_LEN: usize = 43;

#[derive(Debug, thiserror::Error)]
#[error("the system random number generator failed")]
pub struct RandomError;

pub fn generate() -> Result<(Secret, TokenHash), RandomError> {
    let mut bytes = Zeroizing::new([0_u8; OPAQUE_BYTES]);
    SystemRandom::new()
        .fill(bytes.as_mut())
        .map_err(|_| RandomError)?;
    let text = URL_SAFE_NO_PAD.encode(bytes.as_ref());
    let hash = hash(&text);
    Ok((Secret::new(text), hash))
}

pub fn hash(text: &str) -> TokenHash {
    sha256(text.as_bytes())
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0_u8; 32];
    out.copy_from_slice(digest.as_slice());
    out
}

pub fn is_well_formed(text: &str) -> bool {
    text.len() == OPAQUE_LEN
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_values_are_well_formed_distinct_and_hashed() {
        let (first, first_hash) = generate().unwrap();
        let (second, _) = generate().unwrap();
        assert!(is_well_formed(first.expose()));
        assert_ne!(first.expose(), second.expose());
        assert_eq!(hash(first.expose()), first_hash);
        assert_eq!(
            URL_SAFE_NO_PAD.decode(first.expose()).unwrap().len(),
            OPAQUE_BYTES
        );
    }

    #[test]
    fn malformed_values_are_rejected_before_hashing() {
        assert!(!is_well_formed(""));
        assert!(!is_well_formed(&"a".repeat(OPAQUE_LEN - 1)));
        assert!(!is_well_formed(&"a".repeat(OPAQUE_LEN + 1)));
        assert!(!is_well_formed(&format!("{}=", "a".repeat(OPAQUE_LEN - 1))));
    }
}
