use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use aes_gcm::{Aes256Gcm, KeyInit};
use base64ct::{Base64, Encoding};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::config::{KekSource, SecretsConfig};

pub(super) const KEY_LEN: usize = 32;
const ID_BYTES: usize = 8;
const ID_CHARS: usize = ID_BYTES * 2;
const ENCODED_LEN: usize = 44;
const MAX_KEY_FILE_BYTES: usize = 1024;
const HEX: &[u8; 16] = b"0123456789abcdef";
const ID_DOMAIN: &[u8] = b"hail-kek-id-v1";

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error(
        "secrets.kek or secrets.kek_file (HAIL_SECRETS_KEK or HAIL_SECRETS_KEK_FILE) is required; create a key with `hail-server keys generate --out <file>`"
    )]
    Missing,
    #[error("cannot read {origin}: {reason}")]
    Read { origin: String, reason: io::Error },
    #[error("{origin} must be exactly 32 bytes in standard base64 with padding")]
    Format { origin: String },
    #[error("refusing to overwrite {}: the file already exists", .path.display())]
    Exists { path: PathBuf },
    #[error("cannot write {}: {reason}", .path.display())]
    Write { path: PathBuf, reason: io::Error },
    #[error("cannot write {}: {reason}; the partly written file could not be removed ({cleanup}), delete it by hand", .path.display())]
    WriteLeftFile {
        path: PathBuf,
        reason: io::Error,
        cleanup: io::Error,
    },
    #[error("the operating system random number generator failed")]
    Random,
    #[error("cannot encode the generated key")]
    Encode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a key encryption key id must be 16 lowercase hexadecimal characters")]
pub struct InvalidKekId;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KekId(String);

impl KekId {
    fn of(key: &[u8]) -> KekId {
        let mut hasher = Sha256::new();
        hasher.update(ID_DOMAIN);
        hasher.update(key);
        let digest = hasher.finalize();
        let mut id = String::with_capacity(ID_CHARS);
        for byte in &digest[..ID_BYTES] {
            id.push(char::from(HEX[usize::from(byte >> 4)]));
            id.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        KekId(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for KekId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for KekId {
    type Err = InvalidKekId;

    fn from_str(text: &str) -> Result<KekId, InvalidKekId> {
        let valid = text.len() == ID_CHARS
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if valid {
            Ok(KekId(text.to_owned()))
        } else {
            Err(InvalidKekId)
        }
    }
}

pub struct Kek {
    id: KekId,
    cipher: Box<Aes256Gcm>,
}

impl Kek {
    pub fn from_base64(text: &str) -> Result<Kek, KeyError> {
        Kek::decode(text, "the key encryption key")
    }

    fn decode(text: &str, origin: &str) -> Result<Kek, KeyError> {
        let format = || KeyError::Format {
            origin: origin.to_owned(),
        };
        let mut raw = Zeroizing::new([0_u8; KEY_LEN]);
        let decoded = Base64::decode(text.trim(), &mut raw[..])
            .map_err(|_| format())?
            .len();
        if decoded != KEY_LEN {
            return Err(format());
        }
        Kek::from_bytes(&raw[..]).ok_or_else(format)
    }

    fn from_bytes(raw: &[u8]) -> Option<Kek> {
        let cipher = Box::new(Aes256Gcm::new_from_slice(raw).ok()?);
        Some(Kek {
            id: KekId::of(raw),
            cipher,
        })
    }

    pub fn id(&self) -> &KekId {
        &self.id
    }

    pub(super) fn cipher(&self) -> &Aes256Gcm {
        &self.cipher
    }
}

impl fmt::Debug for Kek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kek")
            .field("id", &self.id.as_str())
            .finish_non_exhaustive()
    }
}

pub struct Keyring {
    current: Kek,
    previous: Vec<Kek>,
}

impl Keyring {
    pub fn new(current: Kek, previous: Vec<Kek>) -> Keyring {
        let mut kept: Vec<Kek> = Vec::with_capacity(previous.len());
        for kek in previous {
            if kek.id != current.id && kept.iter().all(|other| other.id != kek.id) {
                kept.push(kek);
            } else {
                tracing::warn!(
                    kek_id = %kek.id,
                    "a key encryption key is configured more than once; using it once"
                );
            }
        }
        Keyring {
            current,
            previous: kept,
        }
    }

    pub fn load(config: &mut SecretsConfig) -> Result<Keyring, KeyError> {
        let current = match config.kek.take() {
            None => return Err(KeyError::Missing),
            Some(KekSource::Value(text)) => Kek::decode(&text, "secrets.kek")?,
            Some(KekSource::File(path)) => read_key_file("secrets.kek_file", &path)?,
        };
        let previous = config
            .previous_keks_files
            .iter()
            .map(|path| read_key_file("secrets.previous_keks_files", path))
            .collect::<Result<Vec<Kek>, KeyError>>()?;
        Ok(Keyring::new(current, previous))
    }

    pub fn current(&self) -> &Kek {
        &self.current
    }

    pub fn previous_ids(&self) -> Vec<KekId> {
        self.previous.iter().map(|kek| kek.id.clone()).collect()
    }

    pub fn find(&self, id: &KekId) -> Option<&Kek> {
        std::iter::once(&self.current)
            .chain(&self.previous)
            .find(|kek| &kek.id == id)
    }
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keyring")
            .field("current", &self.current.id.as_str())
            .field(
                "previous",
                &self
                    .previous
                    .iter()
                    .map(|kek| kek.id.as_str())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

fn read_key_file(key: &str, path: &Path) -> Result<Kek, KeyError> {
    let origin = format!("{key} ({})", path.display());
    let read = |reason| KeyError::Read {
        origin: origin.clone(),
        reason,
    };
    let file = File::open(path).map_err(read)?;
    warn_if_shared(key, path, &file);
    let mut content = Zeroizing::new(Vec::with_capacity(MAX_KEY_FILE_BYTES + 1));
    file.take(MAX_KEY_FILE_BYTES as u64 + 1)
        .read_to_end(&mut content)
        .map_err(read)?;
    let format = || KeyError::Format {
        origin: origin.clone(),
    };
    if content.len() > MAX_KEY_FILE_BYTES {
        return Err(format());
    }
    let text = std::str::from_utf8(&content).map_err(|_| format())?;
    Kek::decode(text, &origin)
}

fn warn_if_shared(key: &str, path: &Path, file: &File) {
    match shared_mode(file) {
        Ok(Some(mode)) => {
            tracing::warn!(
                setting = key,
                path = %path.display(),
                mode = format!("{mode:o}"),
                "a key encryption key file is readable by group or others; make it readable only by the service user (0400 or 0600)"
            );
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(setting = key, path = %path.display(), %error, "cannot read the mode of a key encryption key file");
        }
    }
}

#[cfg(unix)]
pub(crate) fn shared_mode(file: &File) -> io::Result<Option<u32>> {
    use std::os::unix::fs::PermissionsExt;

    let mode = file.metadata()?.permissions().mode();
    Ok((mode & 0o077 != 0).then_some(mode & 0o777))
}

#[cfg(not(unix))]
pub(crate) fn shared_mode(_file: &File) -> io::Result<Option<u32>> {
    Ok(None)
}

pub fn generate_key_file(path: &Path) -> Result<KekId, KeyError> {
    let mut raw = Zeroizing::new([0_u8; KEY_LEN]);
    getrandom::fill(&mut raw[..]).map_err(|_| KeyError::Random)?;
    let mut encoded = Zeroizing::new([0_u8; ENCODED_LEN + 1]);
    let length = Base64::encode(&raw[..], &mut encoded[..ENCODED_LEN])
        .map_err(|_| KeyError::Encode)?
        .len();
    encoded[length] = b'\n';
    let id = KekId::of(&raw[..]);
    let mut file = create_private(path).map_err(|reason| match reason.kind() {
        io::ErrorKind::AlreadyExists => KeyError::Exists {
            path: path.to_owned(),
        },
        _ => KeyError::Write {
            path: path.to_owned(),
            reason,
        },
    })?;
    let written = file
        .write_all(&encoded[..=length])
        .and_then(|()| file.sync_all());
    if let Err(reason) = written {
        drop(file);
        return Err(match std::fs::remove_file(path) {
            Ok(()) => KeyError::Write {
                path: path.to_owned(),
                reason,
            },
            Err(cleanup) => KeyError::WriteLeftFile {
                path: path.to_owned(),
                reason,
                cleanup,
            },
        });
    }
    Ok(id)
}

#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(_path: &Path) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "key files can be created only on Unix, where their mode can be restricted",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_TEXT: &str = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNFZ4k=";
    const KEY_HEX: &str = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

    fn sha256_prefix(bytes: &[u8]) -> String {
        Sha256::digest([b"hail-kek-id-v1".as_slice(), bytes].concat())[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn a_key_is_exactly_32_bytes_of_padded_standard_base64() {
        let raw: Vec<u8> = (0..32)
            .map(|index| u8::from_str_radix(&KEY_HEX[index * 2..index * 2 + 2], 16).unwrap())
            .collect();
        let kek = Kek::from_base64(KEY_TEXT).unwrap();
        assert_eq!(kek.id().as_str(), sha256_prefix(&raw));
        assert_eq!(
            Kek::from_base64(&format!("  {KEY_TEXT}\n")).unwrap().id(),
            kek.id()
        );
        let unpadded = KEY_TEXT.trim_end_matches('=');
        assert!(Kek::from_base64("//////////////////////////////////////////8=").is_ok());
        let url_safe = "__________________________________________8=";
        let non_canonical = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNFZ4l=";
        let short = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNF";
        let long = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNFZ4mrzQ==";
        let inner_space = "q83vASNFZ4mrze8BI0VniavN 7wEjRWeJq83vASNFZ4k=";
        for bad in [
            unpadded,
            url_safe,
            non_canonical,
            short,
            long,
            inner_space,
            "",
        ] {
            let error = Kek::from_base64(bad).unwrap_err().to_string();
            assert!(error.contains("32 bytes"), "{bad}: {error}");
            assert!(bad.is_empty() || !error.contains(bad), "{error}");
        }
    }

    #[test]
    fn key_types_never_print_key_material() {
        let kek = Kek::from_base64(KEY_TEXT).unwrap();
        let id = kek.id().clone();
        let keyring = Keyring::new(kek, vec![Kek::from_base64(KEY_TEXT).unwrap()]);
        let printed = format!("{keyring:?} {:?} {id:?} {id}", keyring.current());
        assert!(printed.contains(id.as_str()));
        assert!(!printed.contains(KEY_TEXT) && !printed.contains(&KEY_TEXT[..20]));
        assert!(!printed.contains(KEY_HEX) && !printed.contains(&KEY_HEX[16..40]));
        assert!(keyring.previous_ids().is_empty());
    }

    #[test]
    fn key_ids_parse_only_in_their_canonical_form() {
        assert!("0123456789abcdef".parse::<KekId>().is_ok());
        for bad in [
            "0123456789ABCDEF",
            "0123456789abcde",
            "0123456789abcdefa",
            "g123456789abcdef",
        ] {
            assert!(bad.parse::<KekId>().is_err(), "{bad}");
        }
    }

    #[test]
    fn key_files_are_trimmed_bounded_and_reported_without_content() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("kek");
        std::fs::write(&good, format!("{KEY_TEXT}\n")).unwrap();
        let kek = read_key_file("secrets.kek_file", &good).unwrap();
        assert_eq!(kek.id(), Kek::from_base64(KEY_TEXT).unwrap().id());

        let huge = dir.path().join("huge");
        std::fs::write(&huge, format!("{KEY_TEXT}{}", " ".repeat(2048))).unwrap();
        let error = read_key_file("secrets.kek_file", &huge)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("secrets.kek_file") && !error.contains(KEY_TEXT),
            "{error}"
        );

        let missing = read_key_file("secrets.kek_file", &dir.path().join("absent"))
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains("cannot read secrets.kek_file"),
            "{missing}"
        );
    }

    #[test]
    fn duplicate_keys_collapse() {
        let other = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        let keyring = Keyring::new(
            Kek::from_base64(KEY_TEXT).unwrap(),
            vec![
                Kek::from_base64(other).unwrap(),
                Kek::from_base64(KEY_TEXT).unwrap(),
                Kek::from_base64(other).unwrap(),
            ],
        );
        let other_id = Kek::from_base64(other).unwrap().id().clone();
        assert_eq!(keyring.previous_ids(), vec![other_id.clone()]);
        assert!(keyring.find(&other_id).is_some());
        assert!(keyring.find(&"0000000000000000".parse().unwrap()).is_none());
    }

    #[test]
    fn loading_takes_the_key_text_out_of_the_configuration() {
        let mut config = SecretsConfig {
            kek: Some(KekSource::Value(Zeroizing::new(KEY_TEXT.to_owned()))),
            previous_keks_files: Vec::new(),
        };
        let keyring = Keyring::load(&mut config).unwrap();
        assert!(config.kek.is_none());
        assert!(!format!("{config:?} {keyring:?}").contains(&KEY_TEXT[..20]));
        assert!(matches!(Keyring::load(&mut config), Err(KeyError::Missing)));
    }
}
