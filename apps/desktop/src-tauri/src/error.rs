use std::fmt::Display;

pub use hail_client::ErrorCode;

pub fn report(context: &str, error: &dyn Display) {
    tracing::warn!(target: "hail_desktop", "{context}: {error}");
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
            (ErrorCode::Busy, "\"busy\""),
            (ErrorCode::NotFound, "\"not_found\""),
            (ErrorCode::Refused, "\"refused\""),
            (ErrorCode::NotSignedIn, "\"not_signed_in\""),
            (ErrorCode::Unavailable, "\"unavailable\""),
            (ErrorCode::AlreadyExists, "\"already_exists\""),
            (ErrorCode::Cancelled, "\"cancelled\""),
        ];
        for (code, wire) in codes {
            assert_eq!(serde_json::to_string(&code).unwrap(), wire);
        }
    }
}
