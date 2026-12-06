const ESCAPED_SPACES: &[&[u8]] = &[
    b"n", b"r", b"t", b"u000a", b"u000d", b"u0009", b"x0a", b"x0d", b"x09",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Break {
    Cr,
    Lf,
}

pub(super) fn backslash_run_end(b: &[u8], at: usize) -> usize {
    let mut end = at;
    while b.get(end) == Some(&b'\\') {
        end += 1;
    }
    end
}

fn escaped_space_at(b: &[u8], at: usize, form: &[u8]) -> bool {
    at > 0
        && b[at - 1] == b'\\'
        && b.get(at..at + form.len())
            .is_some_and(|slice| slice[0] == form[0] && slice[1..].eq_ignore_ascii_case(&form[1..]))
}

pub(super) fn escaped_space_end(b: &[u8], at: usize) -> Option<usize> {
    ESCAPED_SPACES
        .iter()
        .find(|form| escaped_space_at(b, at, form))
        .map(|form| at + form.len())
}

pub(super) fn follows_escaped_space(b: &[u8], at: usize) -> bool {
    ESCAPED_SPACES.iter().any(|form| {
        at.checked_sub(form.len())
            .is_some_and(|start| escaped_space_at(b, start, form))
    })
}

pub(super) fn line_break_at(b: &[u8], at: usize) -> Option<(Break, usize)> {
    match b.get(at)? {
        b'\r' => Some((Break::Cr, 1)),
        b'\n' => Some((Break::Lf, 1)),
        b'\\' => {
            let run = backslash_run_end(b, at);
            escaped_break(&b[run..]).map(|(kind, len)| (kind, run - at + len))
        }
        _ => None,
    }
}

fn escaped_break(rest: &[u8]) -> Option<(Break, usize)> {
    match rest.first()? {
        b'r' => Some((Break::Cr, 1)),
        b'n' => Some((Break::Lf, 1)),
        b'u' => hex_code(rest.get(1..5)?).map(|kind| (kind, 5)),
        b'x' => hex_code(rest.get(1..3)?).map(|kind| (kind, 3)),
        _ => None,
    }
}

fn hex_code(digits: &[u8]) -> Option<Break> {
    let (last, zeros) = digits.split_last()?;
    if !zeros.iter().all(|digit| *digit == b'0') {
        return None;
    }
    match last.to_ascii_lowercase() {
        b'd' => Some(Break::Cr),
        b'a' => Some(Break::Lf),
        _ => None,
    }
}

pub(super) fn line_end(b: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'\r' | b'\n' => return i,
            b'\\' => {
                let run = backslash_run_end(b, i);
                if escaped_break(&b[run..]).is_some() {
                    return i;
                }
                i = run;
            }
            _ => i += 1,
        }
    }
    b.len()
}

fn skip_break(b: &[u8], at: usize) -> usize {
    let Some((kind, len)) = line_break_at(b, at) else {
        return at;
    };
    let next = at + len;
    if kind == Break::Cr
        && let Some((Break::Lf, more)) = line_break_at(b, next)
    {
        return next + more;
    }
    next
}

pub(super) fn is_blank(b: &[u8]) -> bool {
    b.iter().all(|byte| matches!(byte, b' ' | b'\t'))
}

pub(super) fn skip_blanks(b: &[u8], mut at: usize) -> usize {
    while matches!(b.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    at
}

pub(super) fn value_end(b: &[u8], start: usize) -> usize {
    let mut end = line_end(b, start);
    let mut take_next = is_blank(&b[start..end]);
    while end < b.len() {
        let next = skip_break(b, end);
        let continues = match b.get(next) {
            Some(b' ' | b'\t') => true,
            Some(_) => take_next,
            None => false,
        };
        if !continues || next == end {
            break;
        }
        take_next = false;
        end = line_end(b, next);
    }
    end
}

pub(super) fn starts_with_ignore_case(b: &[u8], at: usize, pattern: &[u8]) -> bool {
    b.get(at..at + pattern.len())
        .is_some_and(|slice| slice.eq_ignore_ascii_case(pattern))
}

pub(super) fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
}

pub(super) fn find_byte(b: &[u8], from: usize, needle: u8) -> Option<usize> {
    b.get(from..)?
        .iter()
        .position(|byte| *byte == needle)
        .map(|offset| from + offset)
}
