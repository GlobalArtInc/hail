use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use serde_json::json;
use zeroize::Zeroizing;

pub const TOKEN_REUSE_SECS: u64 = 40 * 60;
pub const MIN_REFRESH_SECS: u64 = 20 * 60;
const APPLE_ID_CHARS: usize = 10;
const MAX_KEY_FILE_BYTES: u64 = 4096;
const PEM_BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
const PEM_END: &str = "-----END PRIVATE KEY-----";

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("cannot read the APNs key file {}: {reason}", .path.display())]
    Read { path: PathBuf, reason: io::Error },
    #[error(
        "the APNs key file {} is not a PKCS#8 P-256 private key in PEM form (the .p8 file from the Apple developer account)",
        .path.display()
    )]
    Format { path: PathBuf },
    #[error("the APNs key is not a PKCS#8 P-256 private key in PEM form")]
    Pem,
    #[error(
        "the APNs key ID must be the 10 uppercase letters and digits shown in the Apple developer account"
    )]
    KeyId,
    #[error(
        "the Apple team ID must be the 10 uppercase letters and digits shown in the Apple developer account"
    )]
    TeamId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("cannot sign the APNs provider token")]
pub struct SigningFailed;

pub fn is_apple_id(text: &str) -> bool {
    text.len() == APPLE_ID_CHARS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

pub struct ProviderKey {
    pair: EcdsaKeyPair,
    key_id: String,
    team_id: String,
}

impl fmt::Debug for ProviderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderKey")
            .field("key_id", &self.key_id)
            .field("team_id", &self.team_id)
            .field("pair", &"<redacted>")
            .finish()
    }
}

impl ProviderKey {
    pub fn load(path: &Path, key_id: &str, team_id: &str) -> Result<ProviderKey, KeyError> {
        let read = |reason| KeyError::Read {
            path: path.to_owned(),
            reason,
        };
        let file = File::open(path).map_err(read)?;
        warn_if_shared(path, &file);
        let mut content = Zeroizing::new(Vec::new());
        file.take(MAX_KEY_FILE_BYTES + 1)
            .read_to_end(&mut content)
            .map_err(read)?;
        let format = || KeyError::Format {
            path: path.to_owned(),
        };
        if content.len() as u64 > MAX_KEY_FILE_BYTES {
            return Err(format());
        }
        ProviderKey::from_pem(&content, key_id, team_id).map_err(|error| match error {
            KeyError::Pem => format(),
            other => other,
        })
    }

    pub fn from_pem(pem: &[u8], key_id: &str, team_id: &str) -> Result<ProviderKey, KeyError> {
        if !is_apple_id(key_id) {
            return Err(KeyError::KeyId);
        }
        if !is_apple_id(team_id) {
            return Err(KeyError::TeamId);
        }
        let der = pkcs8_der(pem)?;
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &SystemRandom::new())
                .map_err(|_| KeyError::Pem)?;
        Ok(ProviderKey {
            pair,
            key_id: key_id.to_owned(),
            team_id: team_id.to_owned(),
        })
    }

    fn sign(&self, issued_at: u64) -> Result<Zeroizing<String>, SigningFailed> {
        let header = json!({"alg": "ES256", "kid": self.key_id});
        let claims = json!({"iss": self.team_id, "iat": issued_at});
        let mut token = Zeroizing::new(URL_SAFE_NO_PAD.encode(header.to_string()));
        token.push('.');
        token.push_str(&URL_SAFE_NO_PAD.encode(claims.to_string()));
        let signature = self
            .pair
            .sign(&SystemRandom::new(), token.as_bytes())
            .map_err(|_| SigningFailed)?;
        token.push('.');
        token.push_str(&URL_SAFE_NO_PAD.encode(signature.as_ref()));
        Ok(token)
    }
}

fn pkcs8_der(pem: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    let text = std::str::from_utf8(pem).map_err(|_| KeyError::Pem)?;
    let start = text.find(PEM_BEGIN).ok_or(KeyError::Pem)? + PEM_BEGIN.len();
    let length = text[start..].find(PEM_END).ok_or(KeyError::Pem)?;
    let body: Zeroizing<String> = Zeroizing::new(
        text[start..start + length]
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect(),
    );
    STANDARD
        .decode(body.as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| KeyError::Pem)
}

fn warn_if_shared(path: &Path, file: &File) {
    match shared_mode(file) {
        Ok(Some(mode)) => tracing::warn!(
            path = %path.display(),
            mode = format!("{mode:o}"),
            "the APNs key file is readable by group or others; make it readable only by the service user (0400 or 0600)"
        ),
        Ok(None) => {}
        Err(error) => tracing::warn!(
            path = %path.display(),
            %error,
            "cannot read the mode of the APNs key file"
        ),
    }
}

#[cfg(unix)]
fn shared_mode(file: &File) -> io::Result<Option<u32>> {
    use std::os::unix::fs::PermissionsExt;

    let mode = file.metadata()?.permissions().mode();
    Ok((mode & 0o077 != 0).then_some(mode & 0o777))
}

#[cfg(not(unix))]
fn shared_mode(_file: &File) -> io::Result<Option<u32>> {
    Ok(None)
}

#[derive(Clone)]
pub(crate) struct Bearer {
    pub(crate) issued_at: u64,
    pub(crate) value: Arc<Zeroizing<String>>,
}

struct Cached {
    bearer: Bearer,
    refused: bool,
}

pub(crate) struct ProviderToken {
    key: ProviderKey,
    cached: Mutex<Option<Cached>>,
}

impl ProviderToken {
    pub(crate) fn new(key: ProviderKey) -> ProviderToken {
        ProviderToken {
            key,
            cached: Mutex::new(None),
        }
    }

    pub(crate) fn bearer_at(&self, now: u64) -> Result<Bearer, SigningFailed> {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = cached.as_ref() {
            let issued_at = entry.bearer.issued_at;
            let keep = match now.checked_sub(issued_at) {
                None => issued_at - now < MIN_REFRESH_SECS,
                Some(age) => age < MIN_REFRESH_SECS || (!entry.refused && age < TOKEN_REUSE_SECS),
            };
            if keep {
                return Ok(entry.bearer.clone());
            }
        }
        let bearer = Bearer {
            issued_at: now,
            value: Arc::new(self.key.sign(now)?),
        };
        *cached = Some(Cached {
            bearer: bearer.clone(),
            refused: false,
        });
        Ok(bearer)
    }

    pub(crate) fn forget(&self, issued_at: u64) {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = cached
            .as_mut()
            .filter(|entry| entry.bearer.issued_at == issued_at)
        {
            entry.refused = true;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ring::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    pub(crate) const KEY_ID: &str = "ABC123DEFG";
    pub(crate) const TEAM_ID: &str = "TEAM456789";

    pub(crate) fn test_pem() -> (String, Vec<u8>) {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        let encoded = STANDARD.encode(pkcs8.as_ref());
        let lines: Vec<&str> = encoded
            .as_bytes()
            .chunks(64)
            .map(|chunk| std::str::from_utf8(chunk).unwrap())
            .collect();
        let pem = format!("{PEM_BEGIN}\n{}\n{PEM_END}\n", lines.join("\n"));
        (pem, pair.public_key().as_ref().to_vec())
    }

    pub(crate) fn decode(token: &str, public_key: &[u8]) -> (Value, Value) {
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let signed = format!("{}.{}", parts[0], parts[1]);
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public_key)
            .verify(signed.as_bytes(), &signature)
            .expect("the provider token signature does not verify");
        let header = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        let claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        (header, claims)
    }

    #[test]
    fn the_provider_token_is_an_es256_jwt_with_key_id_team_and_issue_time() {
        let (pem, public_key) = test_pem();
        let key = ProviderKey::from_pem(pem.as_bytes(), KEY_ID, TEAM_ID).unwrap();
        let token = key.sign(1_700_000_000).unwrap();
        let (header, claims) = decode(&token, &public_key);
        assert_eq!(header, json!({"alg": "ES256", "kid": KEY_ID}));
        assert_eq!(claims, json!({"iss": TEAM_ID, "iat": 1_700_000_000}));
    }

    #[test]
    fn the_token_is_reused_for_forty_minutes_then_replaced() {
        let (pem, _) = test_pem();
        let token =
            ProviderToken::new(ProviderKey::from_pem(pem.as_bytes(), KEY_ID, TEAM_ID).unwrap());
        let first = token.bearer_at(1_000).unwrap();
        let reused = token.bearer_at(1_000 + TOKEN_REUSE_SECS - 1).unwrap();
        assert_eq!(reused.issued_at, 1_000);
        assert_eq!(reused.value, first.value);
        let renewed = token.bearer_at(1_000 + TOKEN_REUSE_SECS).unwrap();
        assert_eq!(renewed.issued_at, 1_000 + TOKEN_REUSE_SECS);
        assert_ne!(renewed.value, first.value);
    }

    #[test]
    fn a_refused_or_backdated_token_is_replaced_no_sooner_than_twenty_minutes_after_it_was_made() {
        let (pem, _) = test_pem();
        let token =
            ProviderToken::new(ProviderKey::from_pem(pem.as_bytes(), KEY_ID, TEAM_ID).unwrap());
        let start = 10_000;
        let first = token.bearer_at(start).unwrap();
        token.forget(start + 1);
        token.forget(start);
        let young = token.bearer_at(start + MIN_REFRESH_SECS - 1).unwrap();
        assert_eq!(young.value, first.value);
        let replaced = token.bearer_at(start + MIN_REFRESH_SECS).unwrap();
        assert_eq!(replaced.issued_at, start + MIN_REFRESH_SECS);
        assert_ne!(replaced.value, first.value);

        let latest = replaced.issued_at;
        token.forget(latest + 1);
        let kept = token.bearer_at(latest + MIN_REFRESH_SECS).unwrap();
        assert_eq!(kept.issued_at, latest);
        let behind = token.bearer_at(latest - MIN_REFRESH_SECS + 1).unwrap();
        assert_eq!(behind.issued_at, latest);
        let far_behind = token.bearer_at(latest - MIN_REFRESH_SECS).unwrap();
        assert_eq!(far_behind.issued_at, latest - MIN_REFRESH_SECS);
    }

    #[test]
    fn keys_and_ids_are_validated_without_echoing_key_material() {
        let (pem, _) = test_pem();
        assert!(matches!(
            ProviderKey::from_pem(pem.as_bytes(), "abc123defg", TEAM_ID),
            Err(KeyError::KeyId)
        ));
        assert!(matches!(
            ProviderKey::from_pem(pem.as_bytes(), KEY_ID, "TEAM45678"),
            Err(KeyError::TeamId)
        ));
        let sec1 = pem.replace("PRIVATE KEY", "EC PRIVATE KEY");
        let body = &pem[PEM_BEGIN.len() + 1..PEM_BEGIN.len() + 65];
        let truncated = format!("{PEM_BEGIN}\n{body}\n{PEM_END}\n");
        for broken in [sec1.as_str(), truncated.as_str(), "", "not a key"] {
            let error = ProviderKey::from_pem(broken.as_bytes(), KEY_ID, TEAM_ID).unwrap_err();
            assert!(matches!(error, KeyError::Pem), "{error}");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.p8");
        std::fs::write(&path, &truncated).unwrap();
        let error = ProviderKey::load(&path, KEY_ID, TEAM_ID)
            .unwrap_err()
            .to_string();
        assert!(error.contains("broken.p8"), "{error}");
        assert!(!error.contains(body), "{error}");
        let good = dir.path().join("good.p8");
        std::fs::write(&good, &pem).unwrap();
        let key = ProviderKey::load(&good, KEY_ID, TEAM_ID).unwrap();
        assert!(!format!("{key:?}").contains(body));
        let missing = ProviderKey::load(&dir.path().join("missing.p8"), KEY_ID, TEAM_ID);
        assert!(matches!(missing, Err(KeyError::Read { .. })));
    }
}
