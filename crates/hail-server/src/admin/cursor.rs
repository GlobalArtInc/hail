use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::problem::FieldErrorCode;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::problem::{Problem, RequestId};
use super::request::{Query, Rejection, reject};
use crate::store::admin_users::NameCursor;
use crate::store::audit::AuditCursor;

const MAX_CURSOR_CHARS: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    Users,
    Groups,
    Members,
    Devices,
    Audit,
}

impl CursorKind {
    fn tag(self) -> &'static str {
        match self {
            CursorKind::Users => "u",
            CursorKind::Groups => "g",
            CursorKind::Members => "m",
            CursorKind::Devices => "d",
            CursorKind::Audit => "a",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    k: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    s: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    t: Option<i128>,
    i: String,
}

fn encode(wire: &Wire) -> Option<String> {
    serde_json::to_vec(wire)
        .ok()
        .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
}

fn decode(text: &str, kind: CursorKind) -> Option<Wire> {
    if text.len() > MAX_CURSOR_CHARS {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    let wire: Wire = serde_json::from_slice(&bytes).ok()?;
    (wire.k == kind.tag()).then_some(wire)
}

fn id_of(wire: &Wire) -> Option<Uuid> {
    Uuid::try_parse(&wire.i).ok()
}

pub fn name_cursor(kind: CursorKind, key: &str, id: Uuid) -> Option<String> {
    encode(&Wire {
        k: kind.tag().to_owned(),
        s: Some(key.to_owned()),
        t: None,
        i: id.to_string(),
    })
}

pub fn time_cursor(kind: CursorKind, at: OffsetDateTime, id: Uuid) -> Option<String> {
    encode(&Wire {
        k: kind.tag().to_owned(),
        s: None,
        t: Some(at.unix_timestamp_nanos()),
        i: id.to_string(),
    })
}

fn invalid(request_id: RequestId) -> Rejection {
    reject(
        Problem::invalid_field("cursor", FieldErrorCode::Invalid),
        request_id,
    )
}

pub fn read_name_cursor(
    query: &Query,
    kind: CursorKind,
    request_id: RequestId,
) -> Result<Option<NameCursor>, Rejection> {
    let Some(text) = query.raw("cursor") else {
        return Ok(None);
    };
    let wire = decode(text, kind).ok_or_else(|| invalid(request_id))?;
    match (id_of(&wire), wire) {
        (
            Some(id),
            Wire {
                s: Some(key),
                t: None,
                ..
            },
        ) => Ok(Some(NameCursor { key, id })),
        _ => Err(invalid(request_id)),
    }
}

pub fn read_time_cursor(
    query: &Query,
    kind: CursorKind,
    request_id: RequestId,
) -> Result<Option<AuditCursor>, Rejection> {
    let Some(text) = query.raw("cursor") else {
        return Ok(None);
    };
    let wire = decode(text, kind).ok_or_else(|| invalid(request_id))?;
    let at = match (id_of(&wire), wire) {
        (
            Some(id),
            Wire {
                s: None,
                t: Some(nanos),
                ..
            },
        ) => OffsetDateTime::from_unix_timestamp_nanos(nanos)
            .ok()
            .map(|at| AuditCursor { at, id }),
        _ => None,
    };
    at.map(Some).ok_or_else(|| invalid(request_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(cursor: &str) -> Query {
        let raw = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("cursor", cursor)
            .finish();
        Query::parse(Some(&raw), &["cursor"], RequestId::new()).unwrap()
    }

    #[test]
    fn cursors_round_trip_and_refuse_another_list_or_garbage() {
        let id = Uuid::now_v7();
        let request_id = RequestId::new();
        let users = name_cursor(CursorKind::Users, "ada lovelace", id).unwrap();
        assert_eq!(
            read_name_cursor(&query(&users), CursorKind::Users, request_id).unwrap(),
            Some(NameCursor {
                key: "ada lovelace".to_owned(),
                id
            })
        );
        assert!(read_name_cursor(&query(&users), CursorKind::Groups, request_id).is_err());
        assert!(read_time_cursor(&query(&users), CursorKind::Users, request_id).is_err());
        let at = OffsetDateTime::from_unix_timestamp_nanos(1_764_000_000_123_456_000).unwrap();
        let audit = time_cursor(CursorKind::Audit, at, id).unwrap();
        assert_eq!(
            read_time_cursor(&query(&audit), CursorKind::Audit, request_id).unwrap(),
            Some(AuditCursor { at, id })
        );
        let longest = "\u{1F600}".repeat(crate::admin::validate::MAX_NAME_CHARS);
        let long = name_cursor(CursorKind::Users, &longest, id).unwrap();
        assert_eq!(
            read_name_cursor(&query(&long), CursorKind::Users, request_id)
                .unwrap()
                .map(|cursor| cursor.key),
            Some(longest)
        );
        for garbage in ["%%%", "bm90LWpzb24", &"a".repeat(MAX_CURSOR_CHARS + 1)] {
            let rejection =
                read_name_cursor(&query(garbage), CursorKind::Users, request_id).unwrap_err();
            assert_eq!(
                rejection.status(),
                axum::http::StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }
}
