use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::problem::Problem;
use super::wire::{has_control, parse_id};

pub const DEFAULT_LIMIT: u32 = 25;
pub const MAX_LIMIT: u32 = 100;
pub const MAX_SEARCH_CHARS: usize = 200;
const MAX_CURSOR_BYTES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub key: String,
    pub id: Uuid,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    k: String,
    i: String,
}

impl Cursor {
    pub fn encode(&self) -> String {
        let wire = Wire {
            k: self.key.clone(),
            i: self.id.to_string(),
        };
        let json = serde_json::to_vec(&wire).unwrap_or_default();
        URL_SAFE_NO_PAD.encode(json)
    }

    fn decode(text: &str) -> Option<Cursor> {
        if text.len() > MAX_CURSOR_BYTES {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
        let wire: Wire = serde_json::from_slice(&bytes).ok()?;
        if has_control(&wire.k) {
            return None;
        }
        Some(Cursor {
            key: wire.k,
            id: parse_id(&wire.i)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListQuery {
    pub limit: u32,
    pub after: Option<Cursor>,
    pub q: Option<String>,
    pub sip_server_id: Option<Uuid>,
    pub unassigned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filters {
    None,
    Accounts,
}

impl Filters {
    fn allows(self, name: &str) -> bool {
        match self {
            Filters::None => false,
            Filters::Accounts => matches!(name, "q" | "sip_server_id" | "unassigned"),
        }
    }
}

pub fn parse<'a>(query: Option<&str>, filters: Filters) -> Result<ListQuery, Problem<'a>> {
    let mut parsed = ListQuery {
        limit: DEFAULT_LIMIT,
        ..ListQuery::default()
    };
    let mut errors = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (name, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let name = name.into_owned();
        if seen.contains(&name) {
            return Err(Problem::bad_request("A query parameter is repeated"));
        }
        seen.push(name.clone());
        let value = value.trim();
        let known = matches!(name.as_str(), "limit" | "cursor") || filters.allows(&name);
        if !known {
            errors.push(FieldError::new(name, FieldErrorCode::UnknownField));
            continue;
        }
        if value.is_empty() {
            continue;
        }
        let failure = match name.as_str() {
            "limit" => match value.parse::<u32>() {
                Ok(limit) if (1..=MAX_LIMIT).contains(&limit) => {
                    parsed.limit = limit;
                    None
                }
                Ok(_) => Some(FieldErrorCode::OutOfRange),
                Err(_) if value.bytes().all(|byte| byte.is_ascii_digit()) => {
                    Some(FieldErrorCode::OutOfRange)
                }
                Err(_) => Some(FieldErrorCode::Invalid),
            },
            "cursor" => match Cursor::decode(value) {
                Some(cursor) => {
                    parsed.after = Some(cursor);
                    None
                }
                None => Some(FieldErrorCode::Invalid),
            },
            "q" if value.chars().count() > MAX_SEARCH_CHARS => Some(FieldErrorCode::TooLong),
            "q" if has_control(value) => Some(FieldErrorCode::Invalid),
            "q" => {
                parsed.q = Some(value.to_owned());
                None
            }
            "sip_server_id" => match parse_id(value) {
                Some(id) => {
                    parsed.sip_server_id = Some(id);
                    None
                }
                None => Some(FieldErrorCode::Invalid),
            },
            "unassigned" => match value {
                "true" => {
                    parsed.unassigned = true;
                    None
                }
                "false" => None,
                _ => Some(FieldErrorCode::Invalid),
            },
            _ => Some(FieldErrorCode::UnknownField),
        };
        if let Some(code) = failure {
            errors.push(FieldError::new(name, code));
        }
    }
    if errors.is_empty() {
        Ok(parsed)
    } else {
        Err(Problem::validation(errors))
    }
}

pub fn like_pattern(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len() + 2);
    pattern.push('%');
    for character in text.to_lowercase().chars() {
        if matches!(character, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(query: &str, filters: Filters) -> Vec<(String, FieldErrorCode)> {
        match parse(Some(query), filters) {
            Ok(_) => Vec::new(),
            Err(problem) => problem
                .field_errors()
                .iter()
                .map(|error| (error.field.clone(), error.code.clone()))
                .collect(),
        }
    }

    #[test]
    fn limits_cursors_and_filters_are_checked() {
        let parsed = parse(Some("limit=100&q=+Ana+&unassigned=true"), Filters::Accounts).unwrap();
        assert_eq!(parsed.limit, 100);
        assert_eq!(parsed.q.as_deref(), Some("Ana"));
        assert!(parsed.unassigned);
        assert_eq!(parse(None, Filters::None).unwrap().limit, DEFAULT_LIMIT);
        assert_eq!(
            parse(Some("limit=&cursor="), Filters::None).unwrap().limit,
            25
        );
        for (query, field, code) in [
            ("limit=0", "limit", FieldErrorCode::OutOfRange),
            ("limit=101", "limit", FieldErrorCode::OutOfRange),
            ("limit=99999999999", "limit", FieldErrorCode::OutOfRange),
            ("limit=ten", "limit", FieldErrorCode::Invalid),
            ("cursor=bm9wZQ", "cursor", FieldErrorCode::Invalid),
            ("sip_server_id=1", "sip_server_id", FieldErrorCode::Invalid),
            ("unassigned=yes", "unassigned", FieldErrorCode::Invalid),
            ("sort=label", "sort", FieldErrorCode::UnknownField),
        ] {
            assert_eq!(
                codes(query, Filters::Accounts),
                vec![(field.to_owned(), code)],
                "{query}"
            );
        }
        assert_eq!(
            codes("q=ana", Filters::None),
            vec![("q".to_owned(), FieldErrorCode::UnknownField)]
        );
        assert!(parse(Some("limit=1&limit=2"), Filters::None).is_err());
    }

    #[test]
    fn cursors_round_trip_and_patterns_escape_wildcards() {
        let cursor = Cursor {
            key: "sales line".to_owned(),
            id: Uuid::now_v7(),
        };
        let query = format!("cursor={}", cursor.encode());
        assert_eq!(
            parse(Some(&query), Filters::None).unwrap().after,
            Some(cursor)
        );
        assert_eq!(like_pattern("A_b%c\\"), "%a\\_b\\%c\\\\%");
        for key in ["a\u{0}b", "a\u{7}b"] {
            let forged = Cursor {
                key: key.to_owned(),
                id: Uuid::now_v7(),
            };
            assert_eq!(
                codes(&format!("cursor={}", forged.encode()), Filters::None),
                vec![("cursor".to_owned(), FieldErrorCode::Invalid)]
            );
        }
    }
}
