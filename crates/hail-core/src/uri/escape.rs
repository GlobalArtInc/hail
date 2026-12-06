use crate::uri::UriError;

pub(super) const ESCAPE_LEN: usize = 3;

pub(super) fn decode(bytes: &[u8], at: usize) -> Result<u8, UriError> {
    let (Some(&high), Some(&low)) = (bytes.get(at + 1), bytes.get(at + 2)) else {
        return Err(UriError::MalformedEscape);
    };
    let (Some(high), Some(low)) = (hex_value(high), hex_value(low)) else {
        return Err(UriError::MalformedEscape);
    };
    let byte = high * 16 + low;
    if byte.is_ascii_control() || !byte.is_ascii() {
        return Err(UriError::IllegalCharacter);
    }
    Ok(byte)
}

pub(super) fn push_escaped(out: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(char::from(HEX[usize::from(byte >> 4)]));
    out.push(char::from(HEX[usize::from(byte & 0x0f)]));
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}
