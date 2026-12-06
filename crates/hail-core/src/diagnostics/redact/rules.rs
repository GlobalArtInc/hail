use std::ops::Range;

use super::text::{backslash_run_end, skip_blanks, starts_with_ignore_case, value_end};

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
];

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

const MIN_JWT_HEAD: usize = 10;
const PEM_HEADER_LIMIT: usize = 64;
const MAX_USERINFO: usize = 1024;

fn is_name_byte(byte: u8) -> bool {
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

fn name_end(b: &[u8], start: usize) -> usize {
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

fn quoted_end(b: &[u8], value: usize) -> Option<usize> {
    let open = backslash_run_end(b, value);
    let quote = *b.get(open).filter(|byte| matches!(byte, b'"' | b'\''))?;
    let depth = open - value;
    let mut i = open + 1;
    while i < b.len() {
        let run = backslash_run_end(b, i);
        if b.get(run) != Some(&quote) {
            i = run.max(i + 1);
        } else if run - i <= depth {
            return Some(run + 1);
        } else {
            i = run + 1;
        }
    }
    Some(b.len())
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
        let Some(separator) = separator_end(b, i) else {
            continue;
        };
        let path_segment = start >= 2 && &b[start - 2..start] == b"::";
        normalized(&b[start..i], &mut buffer);
        if path_segment
            || !SENSITIVE_NAME_PARTS
                .iter()
                .any(|part| buffer.contains(part))
        {
            continue;
        }
        let value = skip_blanks(b, separator);
        let end = value_end(b, value).max(quoted_end(b, value).unwrap_or(0));
        out.push(value..end);
        i = end.max(i);
    }
}

fn url_param_start(b: &[u8], at: usize) -> Option<usize> {
    match b[at] {
        b'?' | b'&' => Some(at + 1),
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
        let token = skip_blanks(b, i);
        if token == i {
            continue;
        }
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

fn userinfo_password(b: &[u8], start: usize, out: &mut Vec<Range<usize>>) {
    let limit = b.len().min(start + MAX_USERINFO);
    let mut end = start;
    while end < limit && !authority_stop(b[end]) {
        end += 1;
    }
    if b.get(end) != Some(&b'@') {
        return;
    }
    if let Some(colon) = b[start..end].iter().position(|byte| *byte == b':') {
        out.push(start + colon + 1..end);
    }
}

pub(super) fn userinfo(b: &[u8], out: &mut Vec<Range<usize>>) {
    for at in 0..b.len() {
        if !matches!(b[at], b':' | b's' | b'S') {
            continue;
        }
        if b[at..].starts_with(b"://") {
            userinfo_password(b, at + 3, out);
            continue;
        }
        if at > 0 && b[at - 1].is_ascii_alphanumeric() {
            continue;
        }
        for scheme in [&b"sips:"[..], &b"sip:"[..]] {
            if starts_with_ignore_case(b, at, scheme) {
                userinfo_password(b, at + scheme.len(), out);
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
