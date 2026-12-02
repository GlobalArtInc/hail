use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::store::refresh_families::TokenHash;

pub const SESSION_BYTES: usize = 32;
pub const SESSION_LEN: usize = 43;

pub fn generate() -> Option<(Secret, TokenHash)> {
    let mut bytes = Zeroizing::new([0_u8; SESSION_BYTES]);
    SystemRandom::new().fill(bytes.as_mut()).ok()?;
    let text = URL_SAFE_NO_PAD.encode(bytes.as_ref());
    let hash = hash(&text);
    Some((Secret::new(text), hash))
}

pub fn hash(text: &str) -> TokenHash {
    let mut out = [0_u8; 32];
    out.copy_from_slice(Sha256::digest(text.as_bytes()).as_slice());
    out
}

pub fn is_well_formed(text: &str) -> bool {
    text.len() == SESSION_LEN
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_carry_256_random_bits_and_are_stored_as_hashes() {
        let (first, first_hash) = generate().unwrap();
        let (second, _) = generate().unwrap();
        assert!(is_well_formed(first.expose()));
        assert_ne!(first.expose(), second.expose());
        assert_eq!(
            URL_SAFE_NO_PAD.decode(first.expose()).unwrap().len(),
            SESSION_BYTES
        );
        assert_eq!(hash(first.expose()), first_hash);
        assert!(!is_well_formed(&first.expose()[1..]));
        assert!(!is_well_formed(&format!("{}=", &first.expose()[1..])));
    }
}
