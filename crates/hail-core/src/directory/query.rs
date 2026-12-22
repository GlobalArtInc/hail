use std::fmt;

use crate::directory::DirectoryError;

pub const MAX_QUERY_CHARS: usize = 64;
pub const DEFAULT_LIMIT: u32 = 20;
pub const MAX_LIMIT: u32 = 50;
pub const MAX_CURSOR_CHARS: usize = 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct DirectoryCursor(String);

impl DirectoryCursor {
    pub fn from_token(token: String) -> Result<DirectoryCursor, DirectoryError> {
        if token.is_empty()
            || token.chars().count() > MAX_CURSOR_CHARS
            || token.chars().any(char::is_control)
        {
            return Err(DirectoryError::InvalidCursor);
        }
        Ok(DirectoryCursor(token))
    }

    pub fn token(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DirectoryCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DirectoryCursor(..)")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct DirectoryQuery {
    text: String,
    limit: u32,
    cursor: Option<DirectoryCursor>,
}

impl DirectoryQuery {
    pub fn new(text: impl Into<String>) -> DirectoryQuery {
        DirectoryQuery {
            text: text.into(),
            limit: DEFAULT_LIMIT,
            cursor: None,
        }
    }

    pub fn limit(mut self, limit: u32) -> DirectoryQuery {
        self.limit = limit;
        self
    }

    pub fn after(mut self, cursor: DirectoryCursor) -> DirectoryQuery {
        self.cursor = Some(cursor);
        self
    }

    pub(crate) fn checked(self) -> Result<Checked, DirectoryError> {
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().any(char::is_control) {
            return Err(DirectoryError::InvalidQuery(
                "the search text must not contain control characters",
            ));
        }
        if text.chars().count() > MAX_QUERY_CHARS {
            return Err(DirectoryError::InvalidQuery(
                "the search text is longer than 64 characters",
            ));
        }
        if !(1..=MAX_LIMIT).contains(&self.limit) {
            return Err(DirectoryError::InvalidQuery(
                "the page size must be between 1 and 50",
            ));
        }
        Ok(Checked {
            text,
            limit: self.limit,
            cursor: self.cursor,
        })
    }
}

impl fmt::Debug for DirectoryQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectoryQuery")
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

pub(crate) struct Checked {
    pub(crate) text: String,
    pub(crate) limit: u32,
    pub(crate) cursor: Option<DirectoryCursor>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub email: Option<String>,
    pub department: Option<String>,
    pub avatar: Option<String>,
    pub source: String,
}

impl fmt::Debug for DirectoryEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectoryEntry")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryPage {
    pub entries: Vec<DirectoryEntry>,
    pub next: Option<DirectoryCursor>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_collapsed_and_bounded() {
        let checked = DirectoryQuery::new("  ann \t  lee ").checked().unwrap();
        assert_eq!(checked.text, "ann lee");
        assert!(
            DirectoryQuery::new("x".repeat(MAX_QUERY_CHARS))
                .checked()
                .is_ok()
        );
        assert!(
            DirectoryQuery::new("x".repeat(MAX_QUERY_CHARS + 1))
                .checked()
                .is_err()
        );
        assert!(DirectoryQuery::new("a\u{7}b").checked().is_err());
    }

    #[test]
    fn page_size_and_cursor_are_bounded() {
        assert!(DirectoryQuery::new("").limit(0).checked().is_err());
        assert!(DirectoryQuery::new("").limit(MAX_LIMIT).checked().is_ok());
        assert!(
            DirectoryQuery::new("")
                .limit(MAX_LIMIT + 1)
                .checked()
                .is_err()
        );
        assert!(DirectoryCursor::from_token(String::new()).is_err());
        assert!(DirectoryCursor::from_token("x".repeat(MAX_CURSOR_CHARS + 1)).is_err());
        assert!(DirectoryCursor::from_token("ok".to_owned()).is_ok());
    }
}
