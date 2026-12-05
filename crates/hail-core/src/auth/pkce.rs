use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::Secret;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::auth::error::AuthError;

const RANDOM_BYTES: usize = 32;

pub(crate) fn random_secret() -> Result<Secret, AuthError> {
    let mut bytes = Zeroizing::new([0u8; RANDOM_BYTES]);
    getrandom::fill(bytes.as_mut()).map_err(|_| AuthError::Random)?;
    Ok(Secret::new(URL_SAFE_NO_PAD.encode(bytes.as_ref())))
}

pub(crate) struct Pkce {
    verifier: Secret,
}

impl Pkce {
    pub(crate) fn generate() -> Result<Pkce, AuthError> {
        Ok(Pkce {
            verifier: random_secret()?,
        })
    }

    pub(crate) fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.expose().as_bytes()))
    }

    pub(crate) fn verifier(&self) -> &Secret {
        &self.verifier
    }
}
