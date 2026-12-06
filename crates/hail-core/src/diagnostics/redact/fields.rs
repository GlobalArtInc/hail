use std::ops::Range;

use super::markup;
use super::rules::{is_name_byte, name_end};
use super::text::{
    backslash_run_end, follows_escaped_space, line_break_at, skip_blanks, starts_with_ignore_case,
    value_end,
};

const DIGEST_SCHEME: &[u8] = b"digest";
const DIGEST_SECRET_PARAM: &[u8] = b"response";
const MAX_INNER_WRAPPERS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub(super) enum Value {
    Rest(usize),
    Element(usize),
    Struct(usize),
    Word(usize),
}

fn is_quote(byte: u8) -> bool {
    matches!(byte, b'"' | b'\'')
}

fn opens_quote(b: &[u8], at: usize) -> bool {
    b.get(backslash_run_end(b, at))
        .copied()
        .is_some_and(is_quote)
}

pub(super) fn skip_space_and_breaks(b: &[u8], mut at: usize) -> usize {
    loop {
        let next = skip_blanks(b, at);
        match line_break_at(b, next) {
            Some((_, len)) => at = next + len,
            None => return next,
        }
    }
}

pub(super) fn quoted_end(b: &[u8], value: usize) -> Option<usize> {
    let open = backslash_run_end(b, value);
    let quote = *b.get(open).filter(|byte| is_quote(**byte))?;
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

fn pair_value(b: &[u8], start: usize, name_end: usize) -> Option<Value> {
    let quoted_before = start > 0 && is_quote(b[start - 1]);
    let close = backslash_run_end(b, name_end);
    if !quoted_before || !b.get(close).copied().is_some_and(is_quote) {
        return None;
    }
    let comma = skip_blanks(b, close + 1);
    if b.get(comma) != Some(&b',') {
        return None;
    }
    inner_value(b, skip_space_and_breaks(b, comma + 1))
}

fn inner_value(b: &[u8], mut at: usize) -> Option<Value> {
    for _ in 0..=MAX_INNER_WRAPPERS {
        if opens_quote(b, at) || b.get(at) == Some(&b'[') {
            return Some(Value::Rest(at));
        }
        let inner = name_end(b, at);
        if inner == at {
            return None;
        }
        if b.get(inner) != Some(&b'(') {
            return struct_value(b, inner);
        }
        at = skip_space_and_breaks(b, inner + 1);
    }
    Some(Value::Rest(at))
}

fn wrapped_value(b: &[u8], name_end: usize) -> Option<Value> {
    if b.get(name_end) != Some(&b'(') {
        return None;
    }
    inner_value(b, skip_space_and_breaks(b, name_end + 1))
}

fn struct_value(b: &[u8], name_end: usize) -> Option<Value> {
    let brace = skip_blanks(b, name_end);
    (b.get(brace) == Some(&b'{')).then(|| Value::Struct(skip_space_and_breaks(b, brace + 1)))
}

pub(super) fn scheme_token(
    b: &[u8],
    word_end: usize,
    is_token_byte: fn(u8) -> bool,
) -> Option<Range<usize>> {
    let token = if b.get(word_end) == Some(&b'(') {
        let value = skip_space_and_breaks(b, word_end + 1);
        if !opens_quote(b, value) {
            return None;
        }
        value
    } else {
        let token = skip_blanks(b, word_end);
        if token == word_end {
            return None;
        }
        token
    };
    if let Some(end) = quoted_end(b, token) {
        return Some(token..end);
    }
    let mut end = token;
    while end < b.len() && is_token_byte(b[end]) {
        end += 1;
    }
    Some(token..end)
}

fn option_value(b: &[u8], start: usize, name_end: usize) -> Option<Value> {
    if !b[start..].starts_with(b"--") {
        return None;
    }
    let value = skip_blanks(b, name_end);
    let separated = value > name_end;
    let present = b
        .get(value)
        .is_some_and(|byte| !matches!(byte, b'\r' | b'\n' | b'-'));
    (separated && present).then_some(Value::Word(value))
}

pub(super) fn unseparated_value(b: &[u8], start: usize, name_end: usize) -> Option<Value> {
    pair_value(b, start, name_end)
        .or_else(|| wrapped_value(b, name_end))
        .or_else(|| struct_value(b, name_end))
        .or_else(|| markup::element_value(b, start, name_end))
        .or_else(|| option_value(b, start, name_end))
}

pub(super) fn value_range(b: &[u8], value: Value) -> Range<usize> {
    match value {
        Value::Rest(start) => start..value_end(b, start).max(quoted_end(b, start).unwrap_or(0)),
        Value::Element(start) => start..markup::element_end(b, start),
        Value::Struct(start) => start..struct_end(b, start),
        Value::Word(start) => match quoted_end(b, start) {
            Some(end) => start..end,
            None => {
                let mut end = start;
                while end < b.len() && !b[end].is_ascii_whitespace() {
                    end += 1;
                }
                start..end
            }
        },
    }
}

fn trimmed_end(b: &[u8], start: usize, mut end: usize) -> usize {
    while end > start && matches!(b[end - 1], b' ' | b'\t') {
        end -= 1;
    }
    end
}

fn struct_end(b: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut i = start;
    while i < b.len() {
        let run = backslash_run_end(b, i);
        if b.get(run).copied().is_some_and(is_quote) {
            i = quoted_end(b, i).unwrap_or(b.len());
            continue;
        }
        if line_break_at(b, i).is_some() {
            return value_end(b, start).max(i);
        }
        match b[i] {
            b'{' => depth += 1,
            b'}' if depth == 0 => return trimmed_end(b, start, i),
            b'}' => depth -= 1,
            _ => {}
        }
        i = run.max(i + 1);
    }
    b.len()
}

fn contains_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

pub(super) fn digest_credentials(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !is_name_byte(b[i - 1]) || follows_escaped_space(b, i);
        if !boundary || !starts_with_ignore_case(b, i, DIGEST_SCHEME) {
            i += 1;
            continue;
        }
        let after = i + DIGEST_SCHEME.len();
        let value = skip_blanks(b, after);
        let param = name_end(b, value);
        if value == after || param == value || b.get(param) != Some(&b'=') {
            i = after;
            continue;
        }
        let end = value_end(b, value);
        if contains_ignore_case(&b[value..end], DIGEST_SECRET_PARAM) {
            out.push(value..end);
        }
        i = end.max(after);
    }
}
