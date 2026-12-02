use aes_gcm::aead::Nonce;
use aes_gcm::{AeadInOut, Aes256Gcm, KeyInit};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use super::SecretError;
use super::key::{KEY_LEN, Kek, KekId, Keyring};

const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const DATA_LABEL: &[u8] = b"hail-secret-v1/data";
const DEK_LABEL: &[u8] = b"hail-secret-v1/dek";
const WIPED_STACK_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Binding<'a> {
    pub org_id: Uuid,
    pub secret_id: Uuid,
    pub purpose: &'a str,
}

pub(super) struct WrappedDek {
    pub kek_id: KekId,
    pub wrapped: Vec<u8>,
    pub nonce: Vec<u8>,
}

pub(super) struct Envelope {
    pub dek: WrappedDek,
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
}

struct Dek(Zeroizing<Vec<u8>>);

impl Dek {
    fn generate() -> Result<Dek, SecretError> {
        let mut bytes = Zeroizing::new(vec![0_u8; KEY_LEN]);
        getrandom::fill(&mut bytes).map_err(|_| SecretError::Random)?;
        Ok(Dek(bytes))
    }

    fn cipher(&self) -> Result<Aes256Gcm, SecretError> {
        Aes256Gcm::new_from_slice(&self.0).map_err(|_| SecretError::Malformed("wrapped_dek"))
    }
}

fn data_aad(binding: &Binding<'_>) -> Vec<u8> {
    let mut aad = Vec::with_capacity(DATA_LABEL.len() + 32 + binding.purpose.len());
    aad.extend_from_slice(DATA_LABEL);
    aad.extend_from_slice(binding.org_id.as_bytes());
    aad.extend_from_slice(binding.secret_id.as_bytes());
    aad.extend_from_slice(binding.purpose.as_bytes());
    aad
}

fn dek_aad(org_id: Uuid, secret_id: Uuid, kek_id: &KekId) -> Vec<u8> {
    let mut aad = Vec::with_capacity(DEK_LABEL.len() + 32 + kek_id.as_str().len());
    aad.extend_from_slice(DEK_LABEL);
    aad.extend_from_slice(org_id.as_bytes());
    aad.extend_from_slice(secret_id.as_bytes());
    aad.extend_from_slice(kek_id.as_str().as_bytes());
    aad
}

fn random_nonce() -> Result<[u8; NONCE_LEN], SecretError> {
    let mut nonce = [0_u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| SecretError::Random)?;
    Ok(nonce)
}

fn seal_bytes(
    cipher: &Aes256Gcm,
    aad: &[u8],
    plaintext: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), SecretError> {
    let nonce = random_nonce()?;
    let mut buffer = Zeroizing::new(Vec::with_capacity(plaintext.len() + TAG_LEN));
    buffer.extend_from_slice(plaintext);
    cipher
        .encrypt_in_place(&Nonce::<Aes256Gcm>::from(nonce), aad, &mut *buffer)
        .map_err(|_| SecretError::TooLarge)?;
    Ok((std::mem::take(&mut *buffer), nonce.to_vec()))
}

fn open_bytes(
    cipher: &Aes256Gcm,
    aad: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
    nonce_column: &'static str,
) -> Result<Zeroizing<Vec<u8>>, SecretError> {
    let nonce =
        Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| SecretError::Malformed(nonce_column))?;
    let mut buffer = Zeroizing::new(Vec::with_capacity(ciphertext.len()));
    buffer.extend_from_slice(ciphertext);
    cipher
        .decrypt_in_place(&nonce, aad, &mut *buffer)
        .map_err(|_| SecretError::Authentication)?;
    Ok(buffer)
}

fn wrap(kek: &Kek, org_id: Uuid, secret_id: Uuid, dek: &Dek) -> Result<WrappedDek, SecretError> {
    let (wrapped, nonce) = seal_bytes(kek.cipher(), &dek_aad(org_id, secret_id, kek.id()), &dek.0)?;
    Ok(WrappedDek {
        kek_id: kek.id().clone(),
        wrapped,
        nonce,
    })
}

fn unwrap(
    keyring: &Keyring,
    org_id: Uuid,
    secret_id: Uuid,
    dek: &WrappedDek,
) -> Result<Dek, SecretError> {
    let kek = keyring
        .find(&dek.kek_id)
        .ok_or_else(|| SecretError::KeyUnavailable {
            kek_ids: vec![dek.kek_id.clone()],
        })?;
    let bytes = open_bytes(
        kek.cipher(),
        &dek_aad(org_id, secret_id, &dek.kek_id),
        &dek.nonce,
        &dek.wrapped,
        "dek_nonce",
    )?;
    if bytes.len() != KEY_LEN {
        return Err(SecretError::Malformed("wrapped_dek"));
    }
    Ok(Dek(bytes))
}

#[inline(never)]
fn wipe_stack() {
    let mut area = [0_u64; WIPED_STACK_BYTES / 8];
    area.zeroize();
}

#[inline(never)]
fn below_this_frame<T>(operation: impl FnOnce() -> T) -> T {
    operation()
}

fn wiping_stack<T>(operation: impl FnOnce() -> T) -> T {
    let result = below_this_frame(operation);
    wipe_stack();
    result
}

pub(super) fn seal(
    kek: &Kek,
    binding: &Binding<'_>,
    plaintext: &[u8],
) -> Result<Envelope, SecretError> {
    wiping_stack(|| {
        let dek = Dek::generate()?;
        let (ciphertext, nonce) = seal_bytes(&dek.cipher()?, &data_aad(binding), plaintext)?;
        Ok(Envelope {
            dek: wrap(kek, binding.org_id, binding.secret_id, &dek)?,
            ciphertext,
            nonce,
        })
    })
}

pub(super) fn open(
    keyring: &Keyring,
    binding: &Binding<'_>,
    envelope: &Envelope,
) -> Result<Zeroizing<Vec<u8>>, SecretError> {
    wiping_stack(|| {
        let dek = unwrap(keyring, binding.org_id, binding.secret_id, &envelope.dek)?;
        open_bytes(
            &dek.cipher()?,
            &data_aad(binding),
            &envelope.nonce,
            &envelope.ciphertext,
            "nonce",
        )
    })
}

pub(super) fn rewrap(
    keyring: &Keyring,
    org_id: Uuid,
    secret_id: Uuid,
    dek: &WrappedDek,
) -> Result<WrappedDek, SecretError> {
    wiping_stack(|| {
        let opened = unwrap(keyring, org_id, secret_id, dek)?;
        wrap(keyring.current(), org_id, secret_id, &opened)
    })
}

#[cfg(test)]
mod tests {
    use aes_gcm::aead::{Aead, Payload};
    use base64ct::{Base64, Encoding};
    use zeroize::ZeroizeOnDrop;

    use super::*;

    const OLD_RAW: [u8; 32] = [0x11; 32];
    const NEW_RAW: [u8; 32] = [0x22; 32];
    const PLAINTEXT: &[u8] = b"pbx password 7f3a";

    fn kek(raw: &[u8; 32]) -> Kek {
        let mut text = [0_u8; 44];
        Kek::from_base64(Base64::encode(raw, &mut text).unwrap()).unwrap()
    }

    fn binding(purpose: &str) -> Binding<'_> {
        Binding {
            org_id: Uuid::from_bytes([0xa0; 16]),
            secret_id: Uuid::from_bytes([0xb0; 16]),
            purpose,
        }
    }

    fn spec_open(raw: &[u8; 32], binding: &Binding<'_>, envelope: &Envelope) -> (Vec<u8>, Vec<u8>) {
        let mut dek_aad = b"hail-secret-v1/dek".to_vec();
        dek_aad.extend_from_slice(binding.org_id.as_bytes());
        dek_aad.extend_from_slice(binding.secret_id.as_bytes());
        dek_aad.extend_from_slice(envelope.dek.kek_id.as_str().as_bytes());
        let dek = Aes256Gcm::new_from_slice(raw)
            .unwrap()
            .decrypt(
                &Nonce::<Aes256Gcm>::try_from(&envelope.dek.nonce[..]).unwrap(),
                Payload {
                    msg: &envelope.dek.wrapped,
                    aad: &dek_aad,
                },
            )
            .unwrap();
        let mut data_aad = b"hail-secret-v1/data".to_vec();
        data_aad.extend_from_slice(binding.org_id.as_bytes());
        data_aad.extend_from_slice(binding.secret_id.as_bytes());
        data_aad.extend_from_slice(binding.purpose.as_bytes());
        let plaintext = Aes256Gcm::new_from_slice(&dek)
            .unwrap()
            .decrypt(
                &Nonce::<Aes256Gcm>::try_from(&envelope.nonce[..]).unwrap(),
                Payload {
                    msg: &envelope.ciphertext,
                    aad: &data_aad,
                },
            )
            .unwrap();
        (dek, plaintext)
    }

    fn probe(
        keyring: &Keyring,
        org_id: Uuid,
        secret_id: Uuid,
        dek: &WrappedDek,
    ) -> Result<(), SecretError> {
        unwrap(keyring, org_id, secret_id, dek).map(drop)
    }

    fn reseal(envelope: &Envelope) -> Envelope {
        Envelope {
            dek: WrappedDek {
                kek_id: envelope.dek.kek_id.clone(),
                wrapped: envelope.dek.wrapped.clone(),
                nonce: envelope.dek.nonce.clone(),
            },
            ciphertext: envelope.ciphertext.clone(),
            nonce: envelope.nonce.clone(),
        }
    }

    #[test]
    fn envelopes_follow_the_documented_layout() {
        let keyring = Keyring::new(kek(&OLD_RAW), Vec::new());
        let binding = binding("sip_account");
        let envelope = seal(keyring.current(), &binding, PLAINTEXT).unwrap();
        assert_eq!(envelope.dek.wrapped.len(), 48);
        assert_eq!(envelope.dek.nonce.len(), 12);
        assert_eq!(envelope.nonce.len(), 12);
        assert_eq!(envelope.ciphertext.len(), PLAINTEXT.len() + 16);
        let (dek, plaintext) = spec_open(&OLD_RAW, &binding, &envelope);
        assert_eq!(dek.len(), 32);
        assert_eq!(plaintext, PLAINTEXT);
        assert_eq!(&*open(&keyring, &binding, &envelope).unwrap(), PLAINTEXT);
    }

    #[test]
    fn every_byte_of_every_stored_field_is_authenticated() {
        let keyring = Keyring::new(kek(&OLD_RAW), Vec::new());
        let binding = binding("sip_account");
        let envelope = seal(keyring.current(), &binding, PLAINTEXT).unwrap();
        let fields: [fn(&mut Envelope) -> &mut Vec<u8>; 4] = [
            |e| &mut e.dek.wrapped,
            |e| &mut e.dek.nonce,
            |e| &mut e.ciphertext,
            |e| &mut e.nonce,
        ];
        for (field, select) in fields.iter().enumerate() {
            let length = select(&mut reseal(&envelope)).len();
            for index in 0..length {
                let mut tampered = reseal(&envelope);
                select(&mut tampered)[index] ^= 0x01;
                assert!(
                    matches!(
                        open(&keyring, &binding, &tampered),
                        Err(SecretError::Authentication)
                    ),
                    "field {field} byte {index}"
                );
            }
        }
        for field in [0, 2] {
            let mut truncated = reseal(&envelope);
            fields[field](&mut truncated).pop();
            let mut extended = reseal(&envelope);
            fields[field](&mut extended).push(0);
            for tampered in [truncated, extended] {
                assert!(matches!(
                    open(&keyring, &binding, &tampered),
                    Err(SecretError::Authentication)
                ));
            }
        }
    }

    #[test]
    fn the_data_is_bound_to_organisation_secret_and_purpose() {
        let original = binding("sip_account");
        let dek = Dek::generate().unwrap();
        let (ciphertext, nonce) =
            seal_bytes(&dek.cipher().unwrap(), &data_aad(&original), PLAINTEXT).unwrap();
        let mut others = Vec::new();
        for index in 0..16 {
            let mut org = *original.org_id.as_bytes();
            org[index] ^= 0x80;
            let mut secret = *original.secret_id.as_bytes();
            secret[index] ^= 0x80;
            others.push((Uuid::from_bytes(org), original.secret_id, "sip_account"));
            others.push((original.org_id, Uuid::from_bytes(secret), "sip_account"));
        }
        for purpose in [
            "signing_key",
            "sip_accounT",
            "sip_accoun",
            "sip_account_",
            "",
        ] {
            others.push((original.org_id, original.secret_id, purpose));
        }
        for (org_id, secret_id, purpose) in others {
            let other = Binding {
                org_id,
                secret_id,
                purpose,
            };
            assert!(
                matches!(
                    open_bytes(
                        &dek.cipher().unwrap(),
                        &data_aad(&other),
                        &nonce,
                        &ciphertext,
                        "nonce"
                    ),
                    Err(SecretError::Authentication)
                ),
                "{org_id} {secret_id} {purpose}"
            );
        }
    }

    #[test]
    fn the_data_key_is_bound_to_organisation_secret_and_key_id() {
        let old = kek(&OLD_RAW);
        let org_id = Uuid::from_bytes([0xa0; 16]);
        let secret_id = Uuid::from_bytes([0xb0; 16]);
        let dek = Dek::generate().unwrap();
        let wrapped = wrap(&old, org_id, secret_id, &dek).unwrap();
        let keyring = Keyring::new(kek(&NEW_RAW), vec![old]);
        assert!(probe(&keyring, org_id, secret_id, &wrapped).is_ok());
        for index in 0..16 {
            let mut other = *secret_id.as_bytes();
            other[index] ^= 0x80;
            let moved = probe(&keyring, org_id, Uuid::from_bytes(other), &wrapped);
            assert!(matches!(moved, Err(SecretError::Authentication)));
            let mut other = *org_id.as_bytes();
            other[index] ^= 0x80;
            let moved = probe(&keyring, Uuid::from_bytes(other), secret_id, &wrapped);
            assert!(matches!(moved, Err(SecretError::Authentication)));
        }
        let relabelled = WrappedDek {
            kek_id: keyring.current().id().clone(),
            wrapped: wrapped.wrapped.clone(),
            nonce: wrapped.nonce.clone(),
        };
        assert!(matches!(
            probe(&keyring, org_id, secret_id, &relabelled),
            Err(SecretError::Authentication)
        ));
    }

    #[test]
    fn every_seal_uses_a_fresh_data_key_and_fresh_nonces() {
        let keyring = Keyring::new(kek(&OLD_RAW), Vec::new());
        let binding = binding("sip_account");
        let first = seal(keyring.current(), &binding, PLAINTEXT).unwrap();
        let second = seal(keyring.current(), &binding, PLAINTEXT).unwrap();
        assert_ne!(first.nonce, second.nonce);
        assert_ne!(first.dek.nonce, second.dek.nonce);
        assert_ne!(first.nonce, first.dek.nonce);
        assert_ne!(first.ciphertext, second.ciphertext);
        assert_ne!(
            spec_open(&OLD_RAW, &binding, &first).0,
            spec_open(&OLD_RAW, &binding, &second).0
        );
    }

    #[test]
    fn rewrapping_keeps_the_data_key_and_changes_only_the_wrapping() {
        let binding = binding("signing_key");
        let envelope = seal(&kek(&OLD_RAW), &binding, PLAINTEXT).unwrap();
        let both = Keyring::new(kek(&NEW_RAW), vec![kek(&OLD_RAW)]);
        let rewrapped = rewrap(&both, binding.org_id, binding.secret_id, &envelope.dek).unwrap();
        assert_eq!(&rewrapped.kek_id, both.current().id());
        assert_ne!(rewrapped.nonce, envelope.dek.nonce);
        let moved = Envelope {
            dek: rewrapped,
            ciphertext: envelope.ciphertext.clone(),
            nonce: envelope.nonce.clone(),
        };
        assert_eq!(
            spec_open(&NEW_RAW, &binding, &moved).0,
            spec_open(&OLD_RAW, &binding, &envelope).0
        );
        let new_only = Keyring::new(kek(&NEW_RAW), Vec::new());
        assert_eq!(&*open(&new_only, &binding, &moved).unwrap(), PLAINTEXT);
        match open(&new_only, &binding, &envelope) {
            Err(SecretError::KeyUnavailable { kek_ids }) => {
                assert_eq!(kek_ids, vec![kek(&OLD_RAW).id().clone()]);
            }
            other => panic!("expected a missing key, got {:?}", other.map(|_| ())),
        }
    }

    #[test]
    fn key_and_plaintext_buffers_are_wiped_on_drop() {
        fn wiped_on_drop<T: ZeroizeOnDrop>() {}
        wiped_on_drop::<Zeroizing<Vec<u8>>>();
        wiped_on_drop::<Aes256Gcm>();
    }
}
