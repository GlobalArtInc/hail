use hail_core::directory::{MAX_CURSOR_CHARS, MAX_LIMIT, MAX_QUERY_CHARS};
use hail_core::history::MAX_SEARCH_CHARS;
use serde_json::Value;

use super::{ensure, text};
use crate::error::ErrorCode;

pub const MAX_HISTORY_CURSOR_BYTES: usize = 64;

fn search_text(args: &Value, key: &str, max_chars: usize) -> Result<(), ErrorCode> {
    match text(args, key) {
        Some(search) => ensure(search.chars().count() <= max_chars),
        None => Ok(()),
    }
}

fn cursor(args: &Value, max_bytes: usize) -> Result<(), ErrorCode> {
    match text(args, "cursor") {
        Some(cursor) => ensure(!cursor.is_empty() && cursor.len() <= max_bytes),
        None => Ok(()),
    }
}

pub fn history_page(args: &Value) -> Result<(), ErrorCode> {
    search_text(args, "search", MAX_SEARCH_CHARS)?;
    cursor(args, MAX_HISTORY_CURSOR_BYTES)
}

pub fn directory_search(args: &Value) -> Result<(), ErrorCode> {
    search_text(args, "text", MAX_QUERY_CHARS)?;
    cursor(args, MAX_CURSOR_CHARS)?;
    match args.get("limit") {
        None | Some(Value::Null) => Ok(()),
        Some(limit) => ensure(
            limit
                .as_u64()
                .is_some_and(|limit| (1..=u64::from(MAX_LIMIT)).contains(&limit)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn refused(check: fn(&Value) -> Result<(), ErrorCode>, args: Value) -> bool {
        check(&args) == Err(ErrorCode::InvalidArgument)
    }

    #[test]
    fn a_history_search_and_cursor_are_short() {
        let at_most = json!({
            "search": "ä".repeat(MAX_SEARCH_CHARS),
            "cursor": "1".repeat(MAX_HISTORY_CURSOR_BYTES)
        });
        assert_eq!(history_page(&at_most), Ok(()));
        assert_eq!(history_page(&json!({})), Ok(()));
        for args in [
            json!({ "search": "a".repeat(MAX_SEARCH_CHARS + 1) }),
            json!({ "cursor": "" }),
            json!({ "cursor": "1".repeat(MAX_HISTORY_CURSOR_BYTES + 1) }),
        ] {
            assert!(refused(history_page, args.clone()), "{args}");
        }
    }

    #[test]
    fn a_directory_search_has_a_short_text_a_bounded_page_and_cursor() {
        let at_most = json!({
            "text": "ä".repeat(MAX_QUERY_CHARS),
            "cursor": "c".repeat(MAX_CURSOR_CHARS),
            "limit": MAX_LIMIT
        });
        assert_eq!(directory_search(&at_most), Ok(()));
        assert_eq!(
            directory_search(&json!({ "text": "", "limit": null })),
            Ok(())
        );
        for args in [
            json!({ "text": "a".repeat(MAX_QUERY_CHARS + 1) }),
            json!({ "text": "a", "limit": MAX_LIMIT + 1 }),
            json!({ "text": "a", "limit": 0 }),
            json!({ "text": "a", "limit": -1 }),
            json!({ "text": "a", "limit": 2.5 }),
            json!({ "text": "a", "limit": "10" }),
            json!({ "text": "a", "limit": u64::MAX }),
            json!({ "text": "a", "cursor": "" }),
            json!({ "text": "a", "cursor": "c".repeat(MAX_CURSOR_CHARS + 1) }),
        ] {
            assert!(refused(directory_search, args.clone()), "{args}");
        }
    }
}
