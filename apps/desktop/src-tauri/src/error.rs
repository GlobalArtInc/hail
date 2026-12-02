use std::fmt::Display;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Failed,
    Stopping,
    InvalidArgument,
    Forbidden,
}

pub fn report(context: &str, error: &dyn Display) {
    eprintln!("hail-desktop: {context}: {error}");
}

#[cfg(test)]
mod tests {
    use super::ErrorCode;

    #[test]
    fn error_codes_serialise_as_bare_snake_case_strings() {
        let codes = [
            (ErrorCode::Failed, "\"failed\""),
            (ErrorCode::Stopping, "\"stopping\""),
            (ErrorCode::InvalidArgument, "\"invalid_argument\""),
            (ErrorCode::Forbidden, "\"forbidden\""),
        ];
        for (code, wire) in codes {
            assert_eq!(serde_json::to_string(&code).unwrap(), wire);
        }
    }
}
