use std::ops::Range;

use super::fields::{Value, scheme_token_start, unseparated_value, value_range};
use super::text::{backslash_run_end, skip_blanks, starts_with_ignore_case};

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
];

const SENSITIVE_NAMES: &[&str] = &["key", "pass", "pw", "psk", "ha1", "refresh", "auth", "salt"];

const URL_SECRET_PARAMS: &[&str] = &[
    "code",
    "key",
    "sig",
    "signature",
    "auth",
    "jwt",
    "ticket",
    "sid",
    "otp",
];

const TOKEN_SCHEMES: &[&[u8]] = &[b"bearer", b"basic"];
const TOKEN_USERINFO_SCHEMES: &[&[u8]] =
    &[b"http", b"https", b"ws", b"wss", b"ftp", b"ftps", b"sftp"];

const MIN_JWT_HEAD: usize = 10;
const PEM_HEADER_LIMIT: usize = 64;
const MAX_USERINFO: usize = 1024;

pub(super) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_base64url_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
}

fn normalized(name: &[u8], buffer: &mut String) {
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

pub(super) fn key_values(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut buffer = String::new();
    let mut i = 0;
    while i < b.len() {
        if !is_name_byte(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i = name_end(b, start);
        let separated = separator_end(b, i).map(|separator| Value::Rest(skip_blanks(b, separator)));
        let Some(value) = separated.or_else(|| unseparated_value(b, start, i)) else {
            continue;
        };
        let path_segment = start >= 2 && &b[start - 2..start] == b"::";
        normalized(&b[start..i], &mut buffer);
        if path_segment || !is_sensitive(&buffer) {
            continue;
        }
        let range = value_range(b, value);
        i = range.end.max(i);
        out.push(range);
    }
}

fn after_amp_entities(b: &[u8], mut at: usize) -> usize {
    while starts_with_ignore_case(b, at, b"amp;") {
        at += 4;
    }
    at
}

fn url_param_start(b: &[u8], at: usize) -> Option<usize> {
    match b[at] {
        b'&' => Some(after_amp_entities(b, at + 1)),
        b'?' | b'#' => Some(at + 1),
        b'%' if starts_with_ignore_case(b, at, b"%3f")
            || starts_with_ignore_case(b, at, b"%26") =>
        {
            Some(at + 3)
        }
        _ => None,
    }
}

fn url_value_end(b: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < b.len() {
        let stop = matches!(
            b[end],
            b'&' | b'#' | b';' | b'"' | b'\'' | b'<' | b'>' | b'\\' | b' ' | b'\t' | b'\r' | b'\n'
        ) || starts_with_ignore_case(b, end, b"%26");
        if stop {
            break;
        }
        end += 1;
    }
    end
}

pub(super) fn url_params(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut buffer = String::new();
    let mut at = 0;
    while at < b.len() {
        let Some(name_start) = url_param_start(b, at) else {
            at += 1;
            continue;
        };
        let name_stop = name_end(b, name_start);
        normalized(&b[name_start..name_stop], &mut buffer);
        let value = match b.get(name_stop) {
            Some(b'=') => Some(name_stop + 1),
            Some(b'%') if starts_with_ignore_case(b, name_stop, b"%3d") => Some(name_stop + 3),
            _ => None,
        };
        let Some(value) = value.filter(|_| URL_SECRET_PARAMS.contains(&buffer.as_str())) else {
            at += 1;
            continue;
        };
        let end = url_value_end(b, value);
        out.push(value..end);
        at = end;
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
        let word = &b[start..i];
        if !TOKEN_SCHEMES
            .iter()
            .any(|scheme| word.eq_ignore_ascii_case(scheme))
        {
            continue;
        }
        let Some(token) = scheme_token_start(b, i) else {
            continue;
        };
        let mut end = token;
        while end < b.len() && is_token_byte(b[end]) {
            end += 1;
        }
        out.push(token..end);
        i = end.max(i);
    }
}

fn authority_stop(byte: u8) -> bool {
    matches!(
        byte,
        b'/' | b'?'
            | b'#'
            | b'@'
            | b' '
            | b'\t'
            | b'\r'
            | b'\n'
            | b'"'
            | b'\''
            | b'<'
            | b'>'
            | b'\\'
            | b','
    )
}

fn userinfo_secret(b: &[u8], start: usize, whole: bool, out: &mut Vec<Range<usize>>) {
    let limit = b.len().min(start + MAX_USERINFO);
    let mut end = start;
    while end < limit && !authority_stop(b[end]) {
        end += 1;
    }
    if b.get(end) != Some(&b'@') {
        return;
    }
    match b[start..end].iter().position(|byte| *byte == b':') {
        Some(colon) => out.push(start + colon + 1..end),
        None if whole => out.push(start..end),
        None => {}
    }
}

fn carries_token_userinfo(b: &[u8], colon: usize) -> bool {
    let mut start = colon;
    while start > 0 && b[start - 1].is_ascii_alphanumeric() {
        start -= 1;
    }
    let boundary = start == 0 || !matches!(b[start - 1], b'+' | b'-' | b'.');
    boundary
        && TOKEN_USERINFO_SCHEMES
            .iter()
            .any(|scheme| b[start..colon].eq_ignore_ascii_case(scheme))
}

pub(super) fn userinfo(b: &[u8], out: &mut Vec<Range<usize>>) {
    for at in 0..b.len() {
        if !matches!(b[at], b':' | b's' | b'S') {
            continue;
        }
        if b[at..].starts_with(b"://") {
            userinfo_secret(b, at + 3, carries_token_userinfo(b, at), out);
            continue;
        }
        if at > 0 && b[at - 1].is_ascii_alphanumeric() {
            continue;
        }
        for scheme in [&b"sips:"[..], &b"sip:"[..]] {
            if starts_with_ignore_case(b, at, scheme) {
                userinfo_secret(b, at + scheme.len(), false, out);
                break;
            }
        }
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
        let boundary = i == 0 || !is_base64url_byte(b[i - 1]);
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

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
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
