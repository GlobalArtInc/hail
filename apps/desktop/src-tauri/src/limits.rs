use hail_core::call_model::MAX_DTMF_DIGITS;
use serde_json::Value;

use crate::error::ErrorCode;

mod lookup;

pub use lookup::{directory_search, history_page};
pub use settings::{device, manual, manual_update};

pub type Check = fn(&Value) -> Result<(), ErrorCode>;

pub const MAX_DEPTH: usize = 3;
pub const MAX_ENTRIES: usize = 32;
pub const MAX_TEXT_BYTES: usize = 1024;
pub const MAX_ID_BYTES: usize = 128;
pub const MAX_CALL_ID_DIGITS: usize = 20;
pub const MAX_ADDRESS_BYTES: usize = 512;
pub const MAX_TARGET_BYTES: usize = 256;
pub const MAX_ANSWER_VALUES: usize = 16;

const IDS: [&str; 5] = ["id", "accountId", "transferId", "methodId", "stepId"];

pub fn bounded(args: &Value) -> Result<(), ErrorCode> {
    within(args, 0)?;
    for key in IDS {
        if let Some(id) = text(args, key) {
            ensure(!id.is_empty() && id.len() <= MAX_ID_BYTES && !has_control(id))?;
        }
    }
    if let Some(call_id) = text(args, "callId") {
        ensure(
            !call_id.is_empty()
                && call_id.len() <= MAX_CALL_ID_DIGITS
                && call_id.bytes().all(|byte| byte.is_ascii_digit()),
        )?;
    }
    Ok(())
}

pub fn none(_: &Value) -> Result<(), ErrorCode> {
    Ok(())
}

pub fn address(args: &Value) -> Result<(), ErrorCode> {
    match text(args, "address") {
        Some(address) => ensure(address.len() <= MAX_ADDRESS_BYTES),
        None => Ok(()),
    }
}

pub fn answer(args: &Value) -> Result<(), ErrorCode> {
    match args.get("values").and_then(Value::as_object) {
        Some(values) => ensure(values.len() <= MAX_ANSWER_VALUES),
        None => Ok(()),
    }
}

pub fn target(args: &Value) -> Result<(), ErrorCode> {
    match text(args, "target") {
        Some(target) => ensure(target.len() <= MAX_TARGET_BYTES && !has_control(target)),
        None => Ok(()),
    }
}

pub fn dtmf(args: &Value) -> Result<(), ErrorCode> {
    match text(args, "digits") {
        Some(digits) => ensure(
            !digits.is_empty()
                && digits.len() <= MAX_DTMF_DIGITS
                && digits
                    .bytes()
                    .all(|digit| matches!(digit, b'0'..=b'9' | b'*' | b'#' | b'A'..=b'D')),
        ),
        None => Ok(()),
    }
}

fn within(value: &Value, depth: usize) -> Result<(), ErrorCode> {
    match value {
        Value::String(text) => ensure(text.len() <= MAX_TEXT_BYTES),
        Value::Array(items) => {
            ensure(depth < MAX_DEPTH && items.len() <= MAX_ENTRIES)?;
            items.iter().try_for_each(|item| within(item, depth + 1))
        }
        Value::Object(entries) => {
            ensure(depth < MAX_DEPTH && entries.len() <= MAX_ENTRIES)?;
            entries.iter().try_for_each(|(key, item)| {
                ensure(key.len() <= MAX_TEXT_BYTES)?;
                within(item, depth + 1)
            })
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => Ok(()),
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn ensure(condition: bool) -> Result<(), ErrorCode> {
    if condition {
        Ok(())
    } else {
        Err(ErrorCode::InvalidArgument)
    }
}

mod settings;
#[cfg(test)]
mod tests;
