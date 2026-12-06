use hail_proto::Secret;
use zeroize::Zeroizing;

use crate::auth::SecretStoreError;

pub(crate) fn into_secret(buffer: &mut Zeroizing<Vec<u8>>) -> Result<Secret, SecretStoreError> {
    match String::from_utf8(std::mem::take(&mut **buffer)) {
        Ok(text) => Ok(Secret::new(text)),
        Err(error) => {
            **buffer = error.into_bytes();
            Err(SecretStoreError::Failed("the stored secret is not UTF-8"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_secret_takes_over_the_buffer_without_a_copy() {
        let mut buffer = Zeroizing::new(b"refresh-token".to_vec());
        let address = buffer.as_ptr();
        let secret = into_secret(&mut buffer).unwrap();
        assert_eq!(secret.expose(), "refresh-token");
        assert_eq!(secret.expose().as_ptr(), address);
        assert!(buffer.is_empty());
    }

    #[test]
    fn an_empty_secret_stays_an_empty_secret() {
        let mut buffer = Zeroizing::new(Vec::new());
        assert_eq!(into_secret(&mut buffer).unwrap().expose(), "");
    }

    #[test]
    fn invalid_bytes_go_back_to_the_wiping_buffer() {
        let bytes = vec![b'k', 0xff, 0xfe, b'y'];
        let mut buffer = Zeroizing::new(bytes.clone());
        let address = buffer.as_ptr();
        assert_eq!(
            into_secret(&mut buffer).unwrap_err(),
            SecretStoreError::Failed("the stored secret is not UTF-8")
        );
        assert_eq!(buffer.as_ptr(), address);
        assert_eq!(*buffer, bytes);
    }
}
