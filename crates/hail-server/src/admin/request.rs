use std::collections::BTreeMap;
use std::net::IpAddr;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::admin::IDEMPOTENCY_KEY;
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use uuid::Uuid;

use super::AdminState;
use super::problem::{Problem, RequestId};
use crate::http::{self, BodyError, PeerAddr};
use crate::oauth::rate_limit;

pub const JSON: &str = "application/json";
const MAX_BODY_BYTES: usize = 64 * 1024;
pub const DEFAULT_LIMIT: u32 = 25;
pub const MAX_LIMIT: u32 = 100;
pub const MAX_QUERY_CHARS: usize = 200;

pub type Rejection = Box<Response>;

pub fn reject(problem: Problem<'_>, request_id: RequestId) -> Rejection {
    Box::new(problem.respond(request_id))
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(JSON))
}

fn field_of(message: &str, prefix: &str) -> Option<String> {
    let rest = message.strip_prefix(prefix)?.strip_prefix('`')?;
    let name = &rest[..rest.find('`')?];
    let plain = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    plain.then(|| name.to_owned())
}

pub fn shape_errors(error: &serde_json::Error) -> Vec<FieldError> {
    let message = error.to_string();
    if let Some(field) = field_of(&message, "unknown field ") {
        return vec![FieldError::new(field, FieldErrorCode::UnknownField)];
    }
    if let Some(field) = field_of(&message, "missing field ") {
        return vec![FieldError::new(field, FieldErrorCode::Required)];
    }
    vec![FieldError::new("", FieldErrorCode::Invalid)]
}

pub struct JsonBody<T> {
    pub value: T,
    pub raw: Bytes,
}

pub async fn read_json<T: DeserializeOwned>(
    state: &AdminState,
    request_id: RequestId,
    headers: &HeaderMap,
    body: Body,
) -> Result<JsonBody<T>, Rejection> {
    if !is_json(headers) {
        return Err(reject(
            Problem::bad_request("The request body must be application/json"),
            request_id,
        ));
    }
    let bytes = match http::read_body(&state.services.readers, body, MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(BodyError::Busy) => return Err(reject(Problem::unavailable(), request_id)),
        Err(BodyError::Timeout | BodyError::Unreadable) => {
            return Err(reject(
                Problem::bad_request("The request body is too large or unreadable"),
                request_id,
            ));
        }
    };
    let parsed: Value = serde_json::from_slice(&bytes).map_err(|_| {
        reject(
            Problem::bad_request("The request body is not JSON"),
            request_id,
        )
    })?;
    let value = T::deserialize(&parsed)
        .map_err(|error| reject(Problem::validation(shape_errors(&error)), request_id))?;
    Ok(JsonBody { value, raw: bytes })
}

pub fn parse_id(text: &str, request_id: RequestId) -> Result<Uuid, Rejection> {
    Uuid::try_parse(text).map_err(|_| reject(Problem::not_found(), request_id))
}

pub fn idempotency_key(
    headers: &HeaderMap,
    request_id: RequestId,
) -> Result<Option<Uuid>, Rejection> {
    let mut values = headers.get_all(IDEMPOTENCY_KEY).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let malformed = || {
        reject(
            Problem::bad_request("Idempotency-Key must be one UUID"),
            request_id,
        )
    };
    if values.next().is_some() {
        return Err(malformed());
    }
    value
        .to_str()
        .ok()
        .and_then(|text| Uuid::try_parse(text.trim()).ok())
        .map(Some)
        .ok_or_else(malformed)
}

pub fn require_match(
    headers: &HeaderMap,
    current: &str,
    request_id: RequestId,
) -> Result<(), Rejection> {
    let values: Vec<&HeaderValue> = headers.get_all(header::IF_MATCH).iter().collect();
    if values.is_empty() {
        return Err(reject(Problem::precondition_required(), request_id));
    }
    let matched = values
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate == current);
    if matched {
        Ok(())
    } else {
        Err(reject(Problem::precondition_failed(), request_id))
    }
}

pub fn client_address(
    state: &AdminState,
    headers: &HeaderMap,
    peer: Option<PeerAddr>,
) -> Option<IpAddr> {
    rate_limit::client_ip(
        peer.map(|peer| peer.0.ip()),
        headers,
        &state.services.trusted_proxies,
    )
}

pub struct Query {
    values: BTreeMap<String, String>,
}

impl Query {
    pub fn parse(
        raw: Option<&str>,
        allowed: &[&str],
        request_id: RequestId,
    ) -> Result<Query, Rejection> {
        let mut values = BTreeMap::new();
        let mut errors = Vec::new();
        let mut seen = Vec::new();
        for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
            let key = key.into_owned();
            if !allowed.contains(&key.as_str()) {
                errors.push(FieldError::new(clean(&key), FieldErrorCode::UnknownField));
                continue;
            }
            if seen.contains(&key) {
                errors.push(FieldError::new(key, FieldErrorCode::Invalid));
                continue;
            }
            seen.push(key.clone());
            let value = value.trim().to_owned();
            if !value.is_empty() {
                values.insert(key, value);
            }
        }
        if errors.is_empty() {
            Ok(Query { values })
        } else {
            Err(reject(Problem::validation(errors), request_id))
        }
    }

    pub fn text(&self, key: &str, request_id: RequestId) -> Result<Option<String>, Rejection> {
        match self.values.get(key) {
            Some(value) if value.chars().count() > MAX_QUERY_CHARS => Err(reject(
                Problem::invalid_field(key, FieldErrorCode::TooLong),
                request_id,
            )),
            Some(value) if value.chars().any(char::is_control) => Err(reject(
                Problem::invalid_field(key, FieldErrorCode::Invalid),
                request_id,
            )),
            other => Ok(other.cloned()),
        }
    }

    pub fn one_of<T: Copy>(
        &self,
        key: &str,
        choices: &[(&str, T)],
        request_id: RequestId,
    ) -> Result<Option<T>, Rejection> {
        let Some(value) = self.values.get(key) else {
            return Ok(None);
        };
        choices
            .iter()
            .find(|(name, _)| name == value)
            .map(|(_, choice)| Some(*choice))
            .ok_or_else(|| {
                reject(
                    Problem::invalid_field(key, FieldErrorCode::Invalid),
                    request_id,
                )
            })
    }

    pub fn uuid(&self, key: &str, request_id: RequestId) -> Result<Option<Uuid>, Rejection> {
        self.values
            .get(key)
            .map(|value| {
                Uuid::try_parse(value).map_err(|_| {
                    reject(
                        Problem::invalid_field(key, FieldErrorCode::Invalid),
                        request_id,
                    )
                })
            })
            .transpose()
    }

    pub fn limit(&self, default: u32, request_id: RequestId) -> Result<u32, Rejection> {
        let Some(value) = self.values.get("limit") else {
            return Ok(default);
        };
        match value.parse::<u32>() {
            Ok(limit) if (1..=MAX_LIMIT).contains(&limit) => Ok(limit),
            Ok(_) => Err(reject(
                Problem::invalid_field("limit", FieldErrorCode::OutOfRange),
                request_id,
            )),
            Err(_) => Err(reject(
                Problem::invalid_field("limit", FieldErrorCode::Invalid),
                request_id,
            )),
        }
    }

    pub fn raw(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

fn clean(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
        .take(64)
        .collect()
}

pub fn json<T: Serialize>(
    status: StatusCode,
    body: &T,
    etag: Option<&str>,
    request_id: RequestId,
) -> Response {
    let bytes = match serde_json::to_vec(body) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot encode an admin response");
            return Problem::internal().respond(request_id);
        }
    };
    let mut response = (
        status,
        [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
        bytes,
    )
        .into_response();
    if let Some(etag) = etag
        && let Ok(value) = HeaderValue::from_str(etag)
    {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

pub fn etag(kind: &str, id: Uuid, version: i64) -> String {
    format!("\"{kind}-{}-{version}\"", id.simple())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn if_match_is_required_and_compared_strongly() {
        let id = RequestId::new();
        let current = "\"user-1-2\"";
        assert_eq!(
            require_match(&headers(&[]), current, id)
                .unwrap_err()
                .status(),
            StatusCode::PRECONDITION_REQUIRED
        );
        for stale in ["\"user-1-1\"", "W/\"user-1-2\"", "user-1-2", ""] {
            let map = {
                let mut map = HeaderMap::new();
                map.insert(header::IF_MATCH, HeaderValue::from_str(stale).unwrap());
                map
            };
            assert_eq!(
                require_match(&map, current, id).unwrap_err().status(),
                StatusCode::PRECONDITION_FAILED,
                "{stale}"
            );
        }
        for fresh in ["\"user-1-2\"", "\"other\", \"user-1-2\"", "*"] {
            let mut map = HeaderMap::new();
            map.insert(header::IF_MATCH, HeaderValue::from_str(fresh).unwrap());
            assert!(require_match(&map, current, id).is_ok(), "{fresh}");
        }
    }

    #[test]
    fn idempotency_keys_are_single_uuids() {
        let id = RequestId::new();
        assert_eq!(idempotency_key(&headers(&[]), id).unwrap(), None);
        let key = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d";
        assert_eq!(
            idempotency_key(&headers(&[("idempotency-key", key)]), id).unwrap(),
            Some(Uuid::parse_str(key).unwrap())
        );
        for bad in [
            headers(&[("idempotency-key", "again")]),
            headers(&[("idempotency-key", key), ("idempotency-key", key)]),
        ] {
            assert_eq!(
                idempotency_key(&bad, id).unwrap_err().status(),
                StatusCode::BAD_REQUEST
            );
        }
    }

    #[test]
    fn queries_reject_unknown_and_repeated_keys_and_ignore_empty_values() {
        let id = RequestId::new();
        let query = Query::parse(
            Some("q=&status=active&limit=5"),
            &["q", "status", "limit"],
            id,
        )
        .unwrap();
        assert_eq!(query.raw("q"), None);
        assert_eq!(query.raw("status"), Some("active"));
        assert_eq!(query.limit(25, id).unwrap(), 5);
        for raw in ["sort=name", "q=a&q=b"] {
            assert!(Query::parse(Some(raw), &["q"], id).is_err(), "{raw}");
        }
        for (raw, expected) in [
            ("limit=0", false),
            ("limit=101", false),
            ("limit=100", true),
        ] {
            let query = Query::parse(Some(raw), &["limit"], id).unwrap();
            assert_eq!(query.limit(25, id).is_ok(), expected, "{raw}");
        }
    }

    #[test]
    fn shape_errors_name_fields_but_never_echo_values() {
        #[derive(serde::Deserialize, Debug)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Shape {
            flag: bool,
        }
        let unknown = serde_json::from_str::<Shape>(r#"{"flag": true, "extra": 1}"#).unwrap_err();
        assert_eq!(
            shape_errors(&unknown),
            vec![FieldError::new("extra", FieldErrorCode::UnknownField)]
        );
        let missing = serde_json::from_str::<Shape>("{}").unwrap_err();
        assert_eq!(
            shape_errors(&missing),
            vec![FieldError::new("flag", FieldErrorCode::Required)]
        );
        let typed = serde_json::from_str::<Shape>(r#"{"flag": "hunter2-secret"}"#).unwrap_err();
        let errors = shape_errors(&typed);
        assert_eq!(errors, vec![FieldError::new("", FieldErrorCode::Invalid)]);
        assert!(!format!("{errors:?}").contains("hunter2"));
    }
}
