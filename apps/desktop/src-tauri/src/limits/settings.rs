use serde_json::Value;

use super::{ensure, has_control, text};
use crate::error::ErrorCode;

pub const MAX_MANUAL_PASSWORD_BYTES: usize = 256;

const MANUAL_TEXT: [&str; 5] = ["label", "displayName", "username", "authUser", "domain"];

pub fn manual(input: &Value) -> Result<(), ErrorCode> {
    for key in MANUAL_TEXT {
        if let Some(value) = text(input, key) {
            ensure(!has_control(value))?;
        }
    }
    match text(input, "password") {
        Some(password) => ensure(
            !password.is_empty()
                && password.len() <= MAX_MANUAL_PASSWORD_BYTES
                && !has_control(password),
        ),
        None => Ok(()),
    }
}

pub fn manual_update(args: &Value) -> Result<(), ErrorCode> {
    match args.get("input") {
        Some(input) => manual(input),
        None => Ok(()),
    }
}

pub fn device(args: &Value) -> Result<(), ErrorCode> {
    match text(args, "device") {
        Some(device) => ensure(!device.is_empty() && !has_control(device)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
