mod encoded;
mod fields;
mod markup;
mod numbers;
mod rules;
mod text;
mod urls;

#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod robustness_tests;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

pub const REDACTED: &str = "[REDACTED]";
const MAX_DEPTH: u8 = 3;
const MAX_PASSES: usize = 8;
const NUMBER_MASK: char = '*';

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NumberPolicy {
    Keep,
    #[default]
    Mask,
}

impl NumberPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            NumberPolicy::Keep => "keep",
            NumberPolicy::Mask => "mask",
        }
    }
}

#[derive(Debug)]
pub struct Redactor {
    mask_numbers: AtomicBool,
}

impl Default for Redactor {
    fn default() -> Redactor {
        Redactor::new(NumberPolicy::default())
    }
}

impl Redactor {
    pub fn new(numbers: NumberPolicy) -> Redactor {
        Redactor {
            mask_numbers: AtomicBool::new(numbers == NumberPolicy::Mask),
        }
    }

    pub fn number_policy(&self) -> NumberPolicy {
        if self.mask_numbers.load(Ordering::Acquire) {
            NumberPolicy::Mask
        } else {
            NumberPolicy::Keep
        }
    }

    pub fn set_number_policy(&self, policy: NumberPolicy) {
        self.mask_numbers
            .store(policy == NumberPolicy::Mask, Ordering::Release);
    }

    pub fn redact(&self, input: &str) -> String {
        self.redact_within(input, MAX_PASSES)
    }

    fn redact_within(&self, input: &str, passes: usize) -> String {
        let mut current = Cow::Borrowed(input);
        for _ in 0..passes {
            let next = self.pass(&current);
            if next == *current {
                return next;
            }
            current = Cow::Owned(next);
        }
        if input.ends_with('\n') {
            format!("{REDACTED}\n")
        } else {
            REDACTED.to_owned()
        }
    }

    fn pass(&self, input: &str) -> String {
        let (text, secrets) = plain_text_and_secrets(input);
        let masked = if self.mask_numbers.load(Ordering::Acquire) {
            numbers::digits_to_mask(text.as_bytes())
        } else {
            Vec::new()
        };
        render(&text, &secrets, &masked)
    }

    pub fn redact_bytes(&self, input: &[u8]) -> String {
        self.redact(&String::from_utf8_lossy(input))
    }
}

fn secret_ranges(text: &str, depth: u8) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut ranges = Vec::new();
    rules::key_values(b, &mut ranges);
    urls::url_params(b, &mut ranges);
    rules::schemes(b, &mut ranges);
    urls::userinfo(b, &mut ranges);
    rules::jwts(b, &mut ranges);
    rules::private_keys(b, &mut ranges);
    fields::digest_credentials(b, &mut ranges);
    if depth < MAX_DEPTH {
        encoded::percent_runs(text, depth, &mut ranges);
        encoded::base64_runs(text, depth, &mut ranges);
        encoded::byte_arrays(text, depth, &mut ranges);
    }
    ranges.retain(|range| range.start < range.end && &b[range.clone()] != REDACTED.as_bytes());
    ranges
}

pub(super) fn plain_text_and_secrets(input: &str) -> (Cow<'_, str>, Vec<Range<usize>>) {
    let text = strip_terminal_escapes(input);
    let secrets = merged(&text, secret_ranges(&text, 0));
    (text, secrets)
}

fn contains_secret(text: &str, depth: u8) -> bool {
    !secret_ranges(text, depth).is_empty()
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

fn merged(text: &str, mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    for range in &mut ranges {
        range.start = floor_boundary(text, range.start.min(text.len()));
        range.end = ceil_boundary(text, range.end.min(text.len()));
    }
    ranges.sort_by_key(|range| range.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

fn render(text: &str, secrets: &[Range<usize>], masked: &[usize]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut masked = masked.iter().peekable();
    let mut at = 0;
    for secret in secrets {
        push_masked(&mut out, text, at, secret.start, &mut masked);
        out.push_str(REDACTED);
        at = secret.end;
    }
    push_masked(&mut out, text, at, text.len(), &mut masked);
    out
}

fn push_masked<'a>(
    out: &mut String,
    text: &str,
    start: usize,
    end: usize,
    masked: &mut std::iter::Peekable<impl Iterator<Item = &'a usize>>,
) {
    let mut at = start;
    while let Some(&&digit) = masked.peek() {
        if digit >= end {
            break;
        }
        masked.next();
        if digit < at {
            continue;
        }
        out.push_str(&text[at..digit]);
        out.push(NUMBER_MASK);
        at = digit + 1;
    }
    out.push_str(&text[at..end]);
}

fn strip_terminal_escapes(input: &str) -> Cow<'_, str> {
    if !input.contains('\u{1b}') {
        return Cow::Borrowed(input);
    }
    let b = input.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != 0x1b {
            out.push(b[i]);
            i += 1;
            continue;
        }
        i += 1;
        match b.get(i) {
            Some(b'[') => {
                i += 1;
                while b.get(i).is_some_and(|byte| (0x20..=0x3f).contains(byte)) {
                    i += 1;
                }
                if b.get(i).is_some_and(|byte| (0x40..=0x7e).contains(byte)) {
                    i += 1;
                }
            }
            Some(b']') => {
                while i < b.len() && b[i] != 0x07 && !(b[i] == 0x1b && b.get(i + 1) == Some(&b'\\'))
                {
                    i += 1;
                }
                i += if b.get(i) == Some(&0x07) { 1 } else { 2 };
            }
            Some(byte) if byte.is_ascii() => i += 1,
            _ => {}
        }
    }
    Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}
