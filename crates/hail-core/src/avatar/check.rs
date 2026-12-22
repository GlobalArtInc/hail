use sha2::{Digest, Sha256};

pub const TOKEN_CHARS: usize = 17;
pub const USER_ID_CHARS: usize = 36;
const HYPHENS: [usize; 4] = [8, 13, 18, 23];

fn lower_hex(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'f')
}

pub fn is_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == TOKEN_CHARS
        && matches!(bytes[0], b'h' | b'g')
        && bytes[1..].iter().copied().all(lower_hex)
}

pub fn is_user_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == USER_ID_CHARS
        && bytes.iter().enumerate().all(|(at, byte)| {
            if HYPHENS.contains(&at) {
                *byte == b'-'
            } else {
                lower_hex(*byte)
            }
        })
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn origin_key(origin: &str) -> [u8; 32] {
    Sha256::digest(origin.as_bytes()).into()
}

pub(crate) fn file_name(origin: &str, user_id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(origin.as_bytes());
    hash.update(b"|");
    hash.update(user_id.as_bytes());
    hex(&hash.finalize())
}

pub(crate) fn is_file_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(lower_hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e";

    #[test]
    fn a_token_is_h_or_g_and_sixteen_lowercase_hex_digits() {
        assert!(is_token("h0123456789abcdef"));
        assert!(is_token("g0000000000000000"));
        for bad in [
            "",
            "h0123456789abcde",
            "h0123456789abcdef0",
            "x0123456789abcdef",
            "H0123456789abcdef",
            "h0123456789ABCDEF",
            "h0123456789abcde/",
            "h../../../../../..",
            "h0123456789abcdeé",
            "h0123456789abcd\u{0}f",
        ] {
            assert!(!is_token(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_user_id_is_a_lowercase_hyphenated_uuid() {
        assert!(is_user_id(ID));
        for bad in [
            String::new(),
            ID.to_uppercase(),
            ID.replace('-', ""),
            format!("{{{ID}}}"),
            format!("{ID}0"),
            "../../../../../../../../../../etc/pass".to_owned(),
            "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7/".to_owned(),
            "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6dé".to_owned(),
            "0190f3a2/7c4e-7b8a-9d1e-2f3a4b5c6d7e".to_owned(),
            "x".repeat(4096),
        ] {
            assert!(!is_user_id(&bad), "{bad:?}");
        }
    }

    #[test]
    fn the_file_name_is_the_hash_of_origin_and_user_and_depends_on_both() {
        let name = file_name("https://hail.example.org", ID);
        assert!(is_file_name(&name));
        assert_eq!(
            name,
            hex(&Sha256::digest(format!("https://hail.example.org|{ID}")))
        );
        assert_ne!(name, file_name("https://other.example.org", ID));
        assert!(!is_file_name(&format!("{name}.tmp")));
        assert!(!is_file_name(&name.to_uppercase()));
    }
}
