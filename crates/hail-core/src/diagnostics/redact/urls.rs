use std::ops::Range;

use super::rules::{name_end, normalized};
use super::text::{follows_escaped_space, starts_with_ignore_case};

const URL_SECRET_PARAMS: &[&str] = &["code", "key", "sig", "auth", "jwt", "ticket", "sid", "otp"];

const URL_SECRET_SUFFIXES: &[&str] = &["signature"];

const TOKEN_USERINFO_SCHEMES: &[&[u8]] =
    &[b"http", b"https", b"ws", b"wss", b"ftp", b"ftps", b"sftp"];

const MAX_USERINFO: usize = 1024;
const MAX_ENTITY_DIGITS: usize = 8;
const AMPERSAND: u32 = 0x26;
const JSON_AMPERSAND: &[u8] = b"\\u0026";

fn numeric_entity_len(b: &[u8], at: usize) -> Option<usize> {
    if b.get(at) != Some(&b'#') {
        return None;
    }
    let hex = matches!(b.get(at + 1), Some(b'x' | b'X'));
    let digits = at + 1 + usize::from(hex);
    let radix = if hex { 16 } else { 10 };
    let mut end = digits;
    while end < b.len() && end - digits < MAX_ENTITY_DIGITS && char::from(b[end]).is_digit(radix) {
        end += 1;
    }
    if end == digits || b.get(end) != Some(&b';') {
        return None;
    }
    let text = std::str::from_utf8(&b[digits..end]).ok()?;
    (u32::from_str_radix(text, radix).ok()? == AMPERSAND).then_some(end + 1 - at)
}

fn after_amp_entities(b: &[u8], mut at: usize) -> usize {
    loop {
        if starts_with_ignore_case(b, at, b"amp;") {
            at += 4;
        } else if let Some(len) = numeric_entity_len(b, at) {
            at += len;
        } else {
            return at;
        }
    }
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
        b'\\' if starts_with_ignore_case(b, at, JSON_AMPERSAND) => Some(at + JSON_AMPERSAND.len()),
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

fn is_secret_param(name: &str) -> bool {
    URL_SECRET_PARAMS.contains(&name)
        || URL_SECRET_SUFFIXES
            .iter()
            .any(|suffix| name.ends_with(suffix))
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
        let Some(value) = value.filter(|_| is_secret_param(&buffer)) else {
            at += 1;
            continue;
        };
        let end = url_value_end(b, value);
        out.push(value..end);
        at = end;
    }
}

fn authority_stop(byte: u8) -> bool {
    matches!(
        byte,
        b'/' | b'?'
            | b'#'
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Userinfo {
    Whole,
    Password,
    SipPassword,
}

fn userinfo_secret(b: &[u8], start: usize, kind: Userinfo, out: &mut Vec<Range<usize>>) {
    let limit = b.len().min(start + MAX_USERINFO);
    let mut last_at = None;
    let mut end = start;
    while end < limit && !authority_stop(b[end]) {
        if b[end] == b';' && kind == Userinfo::SipPassword && last_at.is_some() {
            break;
        }
        if b[end] == b'@' {
            last_at = Some(end);
        }
        end += 1;
    }
    let Some(last_at) = last_at else {
        return;
    };
    if kind == Userinfo::Whole {
        out.push(start..last_at);
        return;
    }
    if let Some(colon) = b[start..last_at].iter().position(|byte| *byte == b':') {
        out.push(start + colon + 1..last_at);
    }
}

fn url_userinfo(b: &[u8], colon: usize) -> Userinfo {
    let mut start = colon;
    while start > 0 && b[start - 1].is_ascii_alphanumeric() && !follows_escaped_space(b, start) {
        start -= 1;
    }
    let boundary = start == 0 || !matches!(b[start - 1], b'-' | b'.');
    let token = boundary
        && TOKEN_USERINFO_SCHEMES
            .iter()
            .any(|scheme| b[start..colon].eq_ignore_ascii_case(scheme));
    if token {
        Userinfo::Whole
    } else {
        Userinfo::Password
    }
}

pub(super) fn userinfo(b: &[u8], out: &mut Vec<Range<usize>>) {
    for at in 0..b.len() {
        if !matches!(b[at], b':' | b's' | b'S') {
            continue;
        }
        if b[at..].starts_with(b"://") {
            userinfo_secret(b, at + 3, url_userinfo(b, at), out);
            continue;
        }
        if at > 0 && b[at - 1].is_ascii_alphanumeric() && !follows_escaped_space(b, at) {
            continue;
        }
        for scheme in [&b"sips:"[..], &b"sip:"[..]] {
            if starts_with_ignore_case(b, at, scheme) {
                userinfo_secret(b, at + scheme.len(), Userinfo::SipPassword, out);
                break;
            }
        }
    }
}
