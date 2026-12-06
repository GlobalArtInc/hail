use std::ops::Range;

use super::REDACTED;
use super::fields::{Value, scheme_token, skip_space_and_breaks, unseparated_value, value_range};
use super::text::{
    backslash_run_end, escaped_space_end, find, follows_escaped_space, skip_blanks,
    starts_with_ignore_case,
};

const SENSITIVE_NAME_PARTS: &[&str] = &[
    "authorization",
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "secret",
    "token",
    "apikey",
    "privatekey",
    "cookie",
    "credential",
    "sessionid",
    "crypto",
    "inline",
    "keymgmt",
    "masterkey",
    "srtpkey",
    "sdeskey",
    "sessionkey",
    "encryptionkey",
    "signingkey",
    "accesskey",
    "keymaterial",
    "codeverifier",
    "devicecode",
    "passcode",
    "signature",
    "hmackey",
    "authkey",
    "sharedkey",
    "licensekey",
    "recoverycode",
    "oauthverifier",
];

const SENSITIVE_NAMES: &[&str] = &[
    "key",
    "pass",
    "pw",
    "psk",
    "ha1",
    "refresh",
    "auth",
    "salt",
    "otp",
    "totp",
    "pin",
    "jwt",
    "bearer",
    "xhailsession",
];

const TOKEN_SCHEMES: &[&[u8]] = &[b"bearer", b"basic"];

const MIN_JWT_HEAD: usize = 10;
const PEM_HEADER_LIMIT: usize = 64;

pub(super) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_base64url_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
}

pub(super) fn normalized(name: &[u8], buffer: &mut String) {
    buffer.clear();
    buffer.extend(
        name.iter()
            .filter(|byte| !matches!(byte, b'_' | b'-'))
            .map(|byte| char::from(byte.to_ascii_lowercase())),
    );
}

pub(super) fn name_end(b: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < b.len() && is_name_byte(b[end]) {
        end += 1;
    }
    end
}

fn separator_end(b: &[u8], name_end: usize) -> Option<usize> {
    let mut at = name_end;
    let quote = backslash_run_end(b, at);
    if matches!(b.get(quote), Some(b'"' | b'\'')) {
        at = quote + 1;
    }
    at = skip_blanks(b, at);
    match b.get(at)? {
        b':' if b.get(at + 1) == Some(&b':') => None,
        b':' => Some(at + 1),
        b'=' if b.get(at + 1) == Some(&b'>') => Some(at + 2),
        b'=' => Some(at + 1),
        b'%' if starts_with_ignore_case(b, at, b"%3a")
            || starts_with_ignore_case(b, at, b"%3d") =>
        {
            Some(at + 3)
        }
        _ => None,
    }
}

fn is_sensitive(name: &str) -> bool {
    SENSITIVE_NAMES.contains(&name) || SENSITIVE_NAME_PARTS.iter().any(|part| name.contains(part))
}

fn name_starts(b: &[u8], start: usize, end: usize) -> impl Iterator<Item = usize> {
    let unescaped = escaped_space_end(b, start).filter(|after| *after < end);
    unescaped.into_iter().chain(std::iter::once(start))
}

fn sensitive_name_start(b: &[u8], start: usize, end: usize, buffer: &mut String) -> Option<usize> {
    name_starts(b, start, end).find(|from| {
        normalized(&b[*from..end], buffer);
        is_sensitive(buffer)
    })
}

fn is_token_scheme(word: &[u8]) -> bool {
    TOKEN_SCHEMES
        .iter()
        .any(|scheme| word.eq_ignore_ascii_case(scheme))
}

fn redacted_call(b: &[u8], open: usize) -> bool {
    let marker = skip_space_and_breaks(b, open + 1);
    if !b[marker..].starts_with(REDACTED.as_bytes()) {
        return false;
    }
    let mut close = skip_space_and_breaks(b, marker + REDACTED.len());
    if b.get(close) == Some(&b',') {
        close = skip_space_and_breaks(b, close + 1);
    }
    b.get(close) == Some(&b')')
}

pub(super) fn key_values(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut buffer = String::new();
    let mut i = 0;
    while i < b.len() {
        if !is_name_byte(b[i]) {
            i += 1;
            continue;
        }
        let first = i;
        i = name_end(b, first);
        let Some(start) = sensitive_name_start(b, first, i, &mut buffer) else {
            continue;
        };
        let path_segment = start >= 2 && &b[start - 2..start] == b"::";
        let scheme_call = is_token_scheme(&b[start..i])
            && b.get(i) == Some(&b'(')
            && (scheme_token(b, i, is_token_byte).is_some() || redacted_call(b, i));
        if path_segment || scheme_call {
            continue;
        }
        let separated = separator_end(b, i).map(|separator| Value::Rest(skip_blanks(b, separator)));
        let Some(value) = separated.or_else(|| unseparated_value(b, start, i)) else {
            continue;
        };
        let range = value_range(b, value);
        i = range.end.max(i);
        out.push(range);
    }
}

pub(super) fn schemes(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_alphabetic() || (i > 0 && is_name_byte(b[i - 1])) {
            i += 1;
            continue;
        }
        let start = i;
        i = name_end(b, start);
        if !name_starts(b, start, i).any(|from| is_token_scheme(&b[from..i])) {
            continue;
        }
        let Some(token) = scheme_token(b, i, is_token_byte) else {
            continue;
        };
        i = token.end.max(i);
        out.push(token);
    }
}

fn base64url_run(b: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < b.len() && is_base64url_byte(b[end]) {
        end += 1;
    }
    end
}

pub(super) fn jwts(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !is_base64url_byte(b[i - 1]) || follows_escaped_space(b, i);
        if !boundary || !b[i..].starts_with(b"eyJ") {
            i += 1;
            continue;
        }
        let head = base64url_run(b, i);
        if head - i < MIN_JWT_HEAD || b.get(head) != Some(&b'.') {
            i = head;
            continue;
        }
        let body = base64url_run(b, head + 1);
        if body == head + 1 || b.get(body) != Some(&b'.') {
            i = body;
            continue;
        }
        let end = base64url_run(b, body + 1);
        out.push(i..end);
        i = end;
    }
}

pub(super) fn private_keys(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut from = 0;
    while let Some(begin) = find(b, from, b"-----BEGIN") {
        let header_end = find(b, begin + 10, b"-----");
        let is_private = header_end.is_some_and(|end| {
            end - begin <= PEM_HEADER_LIMIT && find(&b[..end], begin, b"PRIVATE KEY").is_some()
        });
        if !is_private {
            from = begin + 10;
            continue;
        }
        let end = find(b, begin + 10, b"-----END")
            .and_then(|end| find(b, end + 8, b"-----").map(|close| close + 5))
            .unwrap_or(b.len());
        out.push(begin..end);
        from = end;
    }
}
