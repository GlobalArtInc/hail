use super::text::starts_with_ignore_case;

const KEPT_DIGITS: usize = 2;
const MIN_URI_DIGITS: usize = 5;
const MIN_E164_DIGITS: usize = 7;
const MAX_USER_PART: usize = 64;

fn user_part_stop(byte: u8) -> bool {
    matches!(
        byte,
        b'@' | b';'
            | b'>'
            | b'"'
            | b'\''
            | b' '
            | b'\t'
            | b'\r'
            | b'\n'
            | b'\\'
            | b','
            | b'?'
            | b'&'
    )
}

fn digit_count(b: &[u8]) -> usize {
    b.iter().filter(|byte| byte.is_ascii_digit()).count()
}

fn mask_digits(b: &[u8], start: usize, end: usize, out: &mut Vec<usize>) {
    let digits: Vec<usize> = (start..end).filter(|at| b[*at].is_ascii_digit()).collect();
    let masked = digits.len().saturating_sub(KEPT_DIGITS);
    out.extend_from_slice(&digits[..masked]);
}

fn uri_user(b: &[u8], at: usize, out: &mut Vec<usize>) -> usize {
    let (start, needs_host) = if starts_with_ignore_case(b, at, b"sips:") {
        (at + 5, true)
    } else if starts_with_ignore_case(b, at, b"sip:") {
        (at + 4, true)
    } else if starts_with_ignore_case(b, at, b"tel:") {
        (at + 4, false)
    } else {
        return at + 1;
    };
    let limit = b.len().min(start + MAX_USER_PART);
    let mut end = start;
    while end < limit && !user_part_stop(b[end]) {
        end += 1;
    }
    let user = &b[start..end];
    let phone_like = user
        .iter()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'(' | b')' | b'.'))
        && (!needs_host || (b.get(end) == Some(&b'@') && !user.contains(&b'.')));
    if phone_like && digit_count(user) >= MIN_URI_DIGITS {
        mask_digits(b, start, end, out);
    }
    end.max(at + 1)
}

fn digit_run_end(b: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    end
}

pub(super) fn digits_to_mask(b: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if !boundary {
            i += 1;
            continue;
        }
        match b[i] {
            b's' | b'S' | b't' | b'T' => i = uri_user(b, i, &mut out),
            b'+' => {
                let end = digit_run_end(b, i + 1);
                if end - (i + 1) >= MIN_E164_DIGITS
                    && b.get(end).is_none_or(|byte| !byte.is_ascii_alphanumeric())
                {
                    mask_digits(b, i + 1, end, &mut out);
                }
                i = end.max(i + 1);
            }
            b'"' => {
                let digits_start = if b.get(i + 1) == Some(&b'+') {
                    i + 2
                } else {
                    i + 1
                };
                let end = digit_run_end(b, digits_start);
                if end - digits_start >= MIN_URI_DIGITS && matches!(b.get(end), Some(b'"' | b'\\'))
                {
                    mask_digits(b, digits_start, end, &mut out);
                }
                i = end.max(i + 1);
            }
            _ => i += 1,
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}
