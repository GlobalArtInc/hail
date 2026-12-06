use std::ops::Range;

use super::rules::{is_name_byte, name_end};
use super::text::{
    backslash_run_end, line_break_at, skip_blanks, starts_with_ignore_case, value_end,
};

const DIGEST_SCHEME: &[u8] = b"digest";
const DIGEST_SECRET_PARAM: &[u8] = b"response";
const MAX_INNER_WRAPPERS: usize = 2;

#[derive(Debug, Clone, Copy)]
pub(super) enum Value {
    Rest(usize),
    Element(usize),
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

fn skip_space_and_breaks(b: &[u8], mut at: usize) -> usize {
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
    let value = skip_space_and_breaks(b, comma + 1);
    opens_quote(b, value).then_some(Value::Rest(value))
}

fn inner_wrappers_end(b: &[u8], mut at: usize) -> usize {
    for _ in 0..MAX_INNER_WRAPPERS {
        let inner = name_end(b, at);
        if inner == at || b.get(inner) != Some(&b'(') {
            break;
        }
        at = skip_space_and_breaks(b, inner + 1);
    }
    at
}

fn wrapped_value(b: &[u8], name_end: usize) -> Option<Value> {
    if b.get(name_end) != Some(&b'(') {
        return None;
    }
    let value = inner_wrappers_end(b, skip_space_and_breaks(b, name_end + 1));
    (opens_quote(b, value) || b.get(value) == Some(&b'[')).then_some(Value::Rest(value))
}

fn struct_value(b: &[u8], name_end: usize) -> Option<Value> {
    let brace = skip_blanks(b, name_end);
    (b.get(brace) == Some(&b'{')).then(|| Value::Rest(skip_space_and_breaks(b, brace + 1)))
}

pub(super) fn scheme_token_start(b: &[u8], word_end: usize) -> Option<usize> {
    if b.get(word_end) == Some(&b'(') {
        let open = backslash_run_end(b, word_end + 1);
        return b
            .get(open)
            .copied()
            .is_some_and(is_quote)
            .then_some(open + 1);
    }
    let token = skip_blanks(b, word_end);
    (token > word_end).then_some(token)
}

fn element_value(b: &[u8], start: usize, name_end: usize) -> Option<Value> {
    let opened = start > 0 && b[start - 1] == b'<';
    (opened && b.get(name_end) == Some(&b'>')).then_some(Value::Element(name_end + 1))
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
        .or_else(|| element_value(b, start, name_end))
        .or_else(|| option_value(b, start, name_end))
}

fn find_byte(b: &[u8], from: usize, needle: u8) -> Option<usize> {
    b.get(from..)?
        .iter()
        .position(|byte| *byte == needle)
        .map(|offset| from + offset)
}

pub(super) fn value_range(b: &[u8], value: Value) -> Range<usize> {
    match value {
        Value::Rest(start) => start..value_end(b, start).max(quoted_end(b, start).unwrap_or(0)),
        Value::Element(start) => {
            start..find_byte(b, start, b'<').unwrap_or_else(|| value_end(b, start))
        }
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

fn contains_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

pub(super) fn digest_credentials(b: &[u8], out: &mut Vec<Range<usize>>) {
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !is_name_byte(b[i - 1]);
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
