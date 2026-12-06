use super::fields::Value;
use super::rules::is_name_byte;
use super::text::{find, find_byte, starts_with_ignore_case, value_end};

const MAX_TAG: usize = 512;
const CDATA_OPEN: &[u8] = b"<![CDATA[";
const CDATA_CLOSE: &[u8] = b"]]>";

fn tag_opened(b: &[u8], start: usize) -> bool {
    let Some(before) = start.checked_sub(1) else {
        return false;
    };
    match b[before] {
        b'<' => true,
        b':' => {
            let mut prefix = before;
            while prefix > 0 && is_name_byte(b[prefix - 1]) {
                prefix -= 1;
            }
            prefix < before && prefix > 0 && b[prefix - 1] == b'<'
        }
        _ => false,
    }
}

fn tag_content_start(b: &[u8], name_end: usize) -> Option<usize> {
    match b.get(name_end)? {
        b'>' => return Some(name_end + 1),
        b' ' | b'\t' | b'\r' | b'\n' => {}
        _ => return None,
    }
    let limit = b.len().min(name_end + MAX_TAG);
    let mut at = name_end;
    while at < limit {
        match b[at] {
            quote @ (b'"' | b'\'') => {
                let close = find_byte(&b[..limit], at + 1, quote)?;
                at = close + 1;
            }
            b'>' if b[at - 1] == b'/' => return None,
            b'>' => return Some(at + 1),
            b'<' => return None,
            _ => at += 1,
        }
    }
    None
}

pub(super) fn element_value(b: &[u8], start: usize, name_end: usize) -> Option<Value> {
    if !tag_opened(b, start) {
        return None;
    }
    tag_content_start(b, name_end).map(Value::Element)
}

pub(super) fn element_end(b: &[u8], start: usize) -> usize {
    let mut at = start;
    loop {
        match find_byte(b, at, b'<') {
            Some(open) if starts_with_ignore_case(b, open, CDATA_OPEN) => {
                at = find(b, open + CDATA_OPEN.len(), CDATA_CLOSE)
                    .map_or(b.len(), |close| close + CDATA_CLOSE.len());
            }
            Some(open) => return open,
            None => return value_end(b, start).max(at),
        }
    }
}
