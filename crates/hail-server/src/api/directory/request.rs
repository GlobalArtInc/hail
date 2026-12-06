use axum::http::StatusCode;
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::auth::FormBody;
use hail_proto::directory::{
    DEFAULT_LIMIT, DirectoryQuery, FUZZY_MIN_CHARS, MAX_LIMIT, MAX_QUERY_CHARS,
};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::auth::problem;
use crate::store::directory::{MAX_RANK, Matching, Position, SORT_KEY_CHARS, Search};

const MAX_RAW_TEXT_BYTES: usize = 1024;
const MAX_CURSOR_CHARS: usize = 512;
const CURSOR_VERSION: u8 = 1;
const ID_BYTES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Invalid {
    Query,
    Text,
    TooLong,
    Limit,
    Cursor,
}

impl Invalid {
    pub(super) fn response(self) -> Response {
        let (code, title) = match self {
            Invalid::Query => ("invalid_request", "The query string is invalid"),
            Invalid::Text => (
                "invalid_request",
                "The search text must not contain control characters",
            ),
            Invalid::TooLong => (
                "invalid_request",
                "The search text is longer than 64 characters",
            ),
            Invalid::Limit => ("invalid_request", "The limit must be between 1 and 50"),
            Invalid::Cursor => ("invalid_cursor", "The cursor is not valid"),
        };
        problem(StatusCode::BAD_REQUEST, code, title)
    }
}

pub(super) fn parse(query: Option<&str>) -> Result<Search, Invalid> {
    let query = DirectoryQuery::from_form(query.unwrap_or_default()).map_err(|_| Invalid::Query)?;
    let limit = match query.limit {
        None => DEFAULT_LIMIT,
        Some(limit) if (1..=MAX_LIMIT).contains(&limit) => limit,
        Some(_) => return Err(Invalid::Limit),
    };
    let matching = matching(query.q.as_deref())?;
    let after = query.cursor.as_deref().map(decode).transpose()?;
    Ok(Search {
        matching,
        after,
        limit,
    })
}

fn matching(text: Option<&str>) -> Result<Matching, Invalid> {
    let Some(raw) = text else {
        return Ok(Matching::Everyone);
    };
    if raw.len() > MAX_RAW_TEXT_BYTES {
        return Err(Invalid::TooLong);
    }
    let normalized: String = raw.nfc().collect();
    if normalized.chars().any(char::is_control) {
        return Err(Invalid::Text);
    }
    let text = normalized
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ");
    let length = text.chars().count();
    if length > MAX_QUERY_CHARS {
        Err(Invalid::TooLong)
    } else if length == 0 {
        Ok(Matching::Everyone)
    } else if length < FUZZY_MIN_CHARS {
        Ok(Matching::Prefix(text))
    } else {
        Ok(Matching::Fuzzy(text))
    }
}

pub(super) fn encode(position: &Position) -> Option<String> {
    let rank = u8::try_from(position.rank)
        .ok()
        .filter(|rank| i32::from(*rank) <= MAX_RANK)?;
    let mut bytes = Vec::with_capacity(2 + ID_BYTES + position.sort_key.len());
    bytes.push(CURSOR_VERSION);
    bytes.push(rank);
    bytes.extend_from_slice(position.id.as_bytes());
    bytes.extend_from_slice(position.sort_key.as_bytes());
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

fn decode(text: &str) -> Result<Position, Invalid> {
    if text.len() > MAX_CURSOR_CHARS {
        return Err(Invalid::Cursor);
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| Invalid::Cursor)?;
    let [version, rank, rest @ ..] = bytes.as_slice() else {
        return Err(Invalid::Cursor);
    };
    if *version != CURSOR_VERSION || i32::from(*rank) > MAX_RANK {
        return Err(Invalid::Cursor);
    }
    let (id, key) = rest.split_at_checked(ID_BYTES).ok_or(Invalid::Cursor)?;
    let id = Uuid::from_slice(id).map_err(|_| Invalid::Cursor)?;
    let sort_key = std::str::from_utf8(key).map_err(|_| Invalid::Cursor)?;
    if sort_key.chars().count() > SORT_KEY_CHARS || sort_key.contains('\0') {
        return Err(Invalid::Cursor);
    }
    Ok(Position {
        rank: i32::from(*rank),
        sort_key: sort_key.to_owned(),
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(query: &str) -> Result<Matching, Invalid> {
        parse(Some(query)).map(|search| search.matching)
    }

    #[test]
    fn short_text_matches_prefixes_and_longer_text_also_matches_fuzzily() {
        assert_eq!(matched(""), Ok(Matching::Everyone));
        assert_eq!(matched("q=%20%C2%A0%20"), Ok(Matching::Everyone));
        assert_eq!(matched("q=Pr"), Ok(Matching::Prefix("Pr".to_owned())));
        assert_eq!(matched("q=Pri"), Ok(Matching::Fuzzy("Pri".to_owned())));
        assert_eq!(
            matched("q=%20priya%20%20%20nair%20"),
            Ok(Matching::Fuzzy("priya nair".to_owned()))
        );
        assert_eq!(
            matched("q=%D0%B8%CC%86"),
            Ok(Matching::Prefix("й".to_owned()))
        );
    }

    #[test]
    fn the_search_text_is_limited_to_64_characters_without_control_characters() {
        let longest = "ж".repeat(MAX_QUERY_CHARS);
        assert_eq!(
            matched(&format!("q={longest}")),
            Ok(Matching::Fuzzy(longest.clone()))
        );
        assert_eq!(matched(&format!("q={longest}a")), Err(Invalid::TooLong));
        assert_eq!(
            matched(&format!("q={}", "a".repeat(MAX_RAW_TEXT_BYTES + 1))),
            Err(Invalid::TooLong)
        );
        for control in ["%00", "a%0Ab", "%09", "%7F", "%C2%85"] {
            assert_eq!(
                matched(&format!("q=abc{control}")),
                Err(Invalid::Text),
                "{control}"
            );
        }
        assert_eq!(matched("q=a&q=b"), Err(Invalid::Query));
        assert_eq!(matched("q=%FF"), Err(Invalid::Query));
    }

    #[test]
    fn the_limit_defaults_to_20_and_stays_between_1_and_50() {
        let limit = |query: &str| parse(Some(query)).map(|search| search.limit);
        assert_eq!(limit(""), Ok(DEFAULT_LIMIT));
        assert_eq!(limit("limit=1"), Ok(1));
        assert_eq!(limit("limit=50"), Ok(MAX_LIMIT));
        for bad in [
            "limit=0",
            "limit=51",
            "limit=-1",
            "limit=x",
            "limit=99999999999",
        ] {
            assert!(parse(Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(limit("limit=51"), Err(Invalid::Limit));
    }

    #[test]
    fn cursors_round_trip_and_anything_else_is_refused() {
        let position = Position {
            rank: 37,
            sort_key: "ольга смирнова".to_owned(),
            id: Uuid::now_v7(),
        };
        let cursor = encode(&position).unwrap();
        assert_eq!(decode(&cursor), Ok(position.clone()));
        let longest = Position {
            rank: MAX_RANK,
            sort_key: "\u{10FFFF}".repeat(SORT_KEY_CHARS),
            id: Uuid::nil(),
        };
        let cursor = encode(&longest).unwrap();
        assert!(cursor.len() <= MAX_CURSOR_CHARS);
        assert_eq!(decode(&cursor), Ok(longest));
        for rank in [-1, MAX_RANK + 1] {
            assert_eq!(
                encode(&Position {
                    rank,
                    ..position.clone()
                }),
                None
            );
        }
        let forged = |bytes: Vec<u8>| decode(&URL_SAFE_NO_PAD.encode(bytes));
        let id = position.id.as_bytes().to_vec();
        assert!(forged([vec![2, 0], id.clone()].concat()).is_err());
        assert!(forged([vec![1, 101], id.clone()].concat()).is_err());
        assert!(forged(vec![1, 0, 1, 2]).is_err());
        assert!(forged([vec![1, 0], id.clone(), vec![0xFF]].concat()).is_err());
        assert!(forged([vec![1, 0], id.clone(), b"a\0".to_vec()].concat()).is_err());
        let too_long = "a".repeat(SORT_KEY_CHARS + 1);
        assert!(forged([vec![1, 0], id.clone(), too_long.into_bytes()].concat()).is_err());
        assert!(forged([vec![1, 0], id].concat()).is_ok());
        for text in ["", "=", "AQ==", "!!!!", &"A".repeat(MAX_CURSOR_CHARS + 1)] {
            assert_eq!(decode(text), Err(Invalid::Cursor), "{text}");
        }
    }
}
