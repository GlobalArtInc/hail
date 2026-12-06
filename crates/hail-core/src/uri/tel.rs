use crate::uri::escape::{self, ESCAPE_LEN};
use crate::uri::host;
use crate::uri::{Destination, DialTarget, MAX_NUMBER_SYMBOLS, UriError};

const SEPARATORS: &[u8] = b"-.()";
const ISUB_MARKS: &[u8] = b"-_.!~*'()";
const MAX_PARAM_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Global,
    Local,
}

pub(super) fn uri(number: &str) -> String {
    let mut out = String::from("tel:");
    for byte in number.bytes() {
        if byte == b'#' {
            escape::push_escaped(&mut out, byte);
        } else {
            out.push(char::from(byte));
        }
    }
    out
}

pub(super) fn parse(rest: &str) -> Result<DialTarget, UriError> {
    let mut sections = rest.split(';');
    let number = parse_number(sections.next().unwrap_or_default())?;
    let mut seen = [false; 3];
    for section in sections {
        let (name, value) = section.split_once('=').ok_or(UriError::InvalidParameter)?;
        let slot = if name.eq_ignore_ascii_case("ext") {
            check_extension(value)?;
            0
        } else if name.eq_ignore_ascii_case("isub") {
            check_isub(value)?;
            1
        } else if name.eq_ignore_ascii_case("phone-context") {
            check_context(value)?;
            2
        } else {
            return Err(UriError::UnsupportedParameter);
        };
        if std::mem::replace(&mut seen[slot], true) {
            return Err(UriError::InvalidParameter);
        }
    }
    Ok(DialTarget {
        display: number.clone(),
        destination: Destination::Number(number),
    })
}

fn parse_number(text: &str) -> Result<String, UriError> {
    let (kind, body) = match text.strip_prefix('+') {
        Some(body) => (Kind::Global, body),
        None => (Kind::Local, text),
    };
    let symbols = symbols(body, kind)?;
    if symbols.is_empty() || symbols.len() > MAX_NUMBER_SYMBOLS {
        return Err(UriError::InvalidNumber);
    }
    Ok(match kind {
        Kind::Global => format!("+{symbols}"),
        Kind::Local => symbols,
    })
}

fn symbols(body: &str, kind: Kind) -> Result<String, UriError> {
    let bytes = body.as_bytes();
    let mut out = String::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let (value, width) = if byte == b'%' {
            (escape::decode(bytes, at)?, ESCAPE_LEN)
        } else {
            (byte, 1)
        };
        match value {
            b'0'..=b'9' => out.push(char::from(value)),
            b'*' | b'#' if kind == Kind::Local => out.push(char::from(value)),
            b' ' if width == ESCAPE_LEN => {}
            _ if width == 1 && SEPARATORS.contains(&value) => {}
            _ => return Err(UriError::InvalidNumber),
        }
        at += width;
    }
    Ok(out)
}

fn check_extension(value: &str) -> Result<(), UriError> {
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    let allowed = value
        .bytes()
        .all(|byte| byte.is_ascii_digit() || SEPARATORS.contains(&byte));
    if allowed && (1..=MAX_NUMBER_SYMBOLS).contains(&digits) {
        Ok(())
    } else {
        Err(UriError::InvalidParameter)
    }
}

fn check_isub(value: &str) -> Result<(), UriError> {
    let allowed = value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || ISUB_MARKS.contains(&byte));
    if allowed && (1..=MAX_PARAM_LEN).contains(&value.len()) {
        Ok(())
    } else {
        Err(UriError::InvalidParameter)
    }
}

fn check_context(value: &str) -> Result<(), UriError> {
    let valid = match value.strip_prefix('+') {
        Some(_) => parse_number(value).is_ok(),
        None => host::parse_domain(value).is_ok(),
    };
    if valid {
        Ok(())
    } else {
        Err(UriError::InvalidParameter)
    }
}
