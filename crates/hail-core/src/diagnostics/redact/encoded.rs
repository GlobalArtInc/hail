use std::ops::Range;

use base64::Engine;
use base64::engine::general_purpose::{GeneralPurpose, NO_PAD};
use base64::engine::{DecodePaddingMode, GeneralPurpose as Engine64};

use super::contains_secret;
use super::text::line_break_at;

const MIN_BASE64_RUN: usize = 16;
const MIN_BYTE_ARRAY: usize = 8;

const LENIENT: GeneralPurpose = Engine64::new(
    &base64::alphabet::STANDARD,
    NO_PAD
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn is_url_byte(byte: u8) -> bool {
    byte.is_ascii_graphic() && !matches!(byte, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'`')
}

fn hex_value(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

fn percent_escape_at(b: &[u8], at: usize) -> Option<u8> {
    if b.get(at) != Some(&b'%') {
        return None;
    }
    Some(hex_value(*b.get(at + 1)?)? << 4 | hex_value(*b.get(at + 2)?)?)
}

fn percent_decode(run: &[u8]) -> String {
    let mut decoded = Vec::with_capacity(run.len());
    let mut i = 0;
    while i < run.len() {
        if let Some(byte) = percent_escape_at(run, i) {
            decoded.push(byte);
            i += 3;
        } else {
            decoded.push(run[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

pub(super) fn percent_runs(text: &str, depth: u8, out: &mut Vec<Range<usize>>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !is_url_byte(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        let mut escaped = false;
        while i < b.len() && is_url_byte(b[i]) {
            escaped |= percent_escape_at(b, i).is_some();
            i += 1;
        }
        if escaped && contains_secret(&percent_decode(&b[start..i]), depth + 1) {
            out.push(start..i);
        }
    }
}

fn is_base64_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'-' | b'_')
}

fn canonical(byte: u8) -> u8 {
    match byte {
        b'-' => b'+',
        b'_' => b'/',
        other => other,
    }
}

fn base64_run(b: &[u8], start: usize, clean: &mut Vec<u8>) -> (usize, usize) {
    clean.clear();
    let mut i = start;
    let mut end = start;
    let mut resume = start;
    while i < b.len() {
        if is_base64_byte(b[i]) {
            clean.push(canonical(b[i]));
            i += 1;
            end = i;
            continue;
        }
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'/') {
            clean.push(b'/');
            i += 2;
            end = i;
            continue;
        }
        let mut after = i;
        while let Some((_, len)) = line_break_at(b, after) {
            after += len;
        }
        if after > i && b.get(after).copied().is_some_and(is_base64_byte) {
            i = after;
            continue;
        }
        resume = after;
        break;
    }
    while b.get(end) == Some(&b'=') {
        end += 1;
    }
    (end, resume.max(end))
}

fn decodes_to_secret(clean: &[u8], depth: u8) -> bool {
    (0..4).any(|offset| {
        let Some(shifted) = clean.get(offset..) else {
            return false;
        };
        let usable = if shifted.len() % 4 == 1 {
            &shifted[..shifted.len() - 1]
        } else {
            shifted
        };
        LENIENT
            .decode(usable)
            .is_ok_and(|bytes| contains_secret(&String::from_utf8_lossy(&bytes), depth + 1))
    })
}

pub(super) fn base64_runs(text: &str, depth: u8, out: &mut Vec<Range<usize>>) {
    let b = text.as_bytes();
    let mut clean = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !is_base64_byte(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        let (end, resume) = base64_run(b, start, &mut clean);
        if clean.len() >= MIN_BASE64_RUN && decodes_to_secret(&clean, depth) {
            out.push(start..end);
        }
        i = resume;
    }
}

fn skip_space(b: &[u8], mut at: usize) -> usize {
    while b.get(at).is_some_and(|byte| byte.is_ascii_whitespace()) {
        at += 1;
    }
    at
}

fn byte_array(b: &[u8], open: usize) -> Option<(Vec<u8>, usize)> {
    let mut bytes = Vec::new();
    let mut at = open + 1;
    loop {
        at = skip_space(b, at);
        if b.get(at) == Some(&b']') {
            return Some((bytes, at + 1));
        }
        let digits = b
            .get(at..)?
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digits == 0 || digits > 3 {
            return None;
        }
        let value: u16 = std::str::from_utf8(&b[at..at + digits])
            .ok()?
            .parse()
            .ok()?;
        bytes.push(u8::try_from(value).ok()?);
        at = skip_space(b, at + digits);
        match b.get(at)? {
            b',' => at += 1,
            b']' => return Some((bytes, at + 1)),
            _ => return None,
        }
    }
}

pub(super) fn byte_arrays(text: &str, depth: u8, out: &mut Vec<Range<usize>>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'[' {
            i += 1;
            continue;
        }
        match byte_array(b, i) {
            Some((bytes, end)) => {
                if bytes.len() >= MIN_BYTE_ARRAY
                    && contains_secret(&String::from_utf8_lossy(&bytes), depth + 1)
                {
                    out.push(i..end);
                }
                i = end;
            }
            None => i += 1,
        }
    }
}
