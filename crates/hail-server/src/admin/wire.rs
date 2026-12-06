use axum::body::{Body, Bytes, to_bytes};
use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;
use uuid::Uuid;
use zeroize::Zeroize;

use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use crate::http::{self, BodyError};
use crate::store::StoreError;
use crate::store::audit::NewAuditEvent;

pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
pub const IDEMPOTENCY_REPLAYED: HeaderName = HeaderName::from_static("idempotency-replayed");
const JSON: &str = "application/json";
const ANY: &str = "*";

pub fn etag(kind: &str, id: Uuid, revision: i64) -> String {
    format!("\"{kind}-{}-{revision}\"", id.simple())
}

pub fn json_response<T: Serialize>(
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
    if let Some(value) = etag.and_then(|etag| HeaderValue::from_str(etag).ok()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

pub fn path_id(path: Result<Path<String>, PathRejection>) -> Option<Uuid> {
    path.ok().and_then(|Path(text)| parse_id(&text))
}

pub fn parse_id(text: &str) -> Option<Uuid> {
    if text.len() != uuid::fmt::Hyphenated::LENGTH {
        return None;
    }
    Uuid::try_parse(text).ok()
}

pub enum Precondition {
    Missing,
    Given(String),
}

impl Precondition {
    pub fn of(headers: &HeaderMap) -> Precondition {
        let mut values = headers.get_all(header::IF_MATCH).iter();
        let first = values.next();
        let value = match (first, values.next()) {
            (Some(value), None) => value.to_str().map(str::trim).unwrap_or_default(),
            (None, _) => return Precondition::Missing,
            (Some(_), Some(_)) => "",
        };
        if value.is_empty() {
            return Precondition::Missing;
        }
        Precondition::Given(value.to_owned())
    }

    pub fn require<'a>(headers: &HeaderMap) -> Result<String, Problem<'a>> {
        match Precondition::of(headers) {
            Precondition::Missing => Err(Problem::precondition_required()),
            Precondition::Given(value) => Ok(value),
        }
    }
}

pub fn matches(given: &str, current: &str) -> bool {
    given.as_bytes() == current.as_bytes()
}

pub fn idempotency_key<'a>(headers: &HeaderMap) -> Result<Option<Uuid>, Problem<'a>> {
    let mut values = headers.get_all(IDEMPOTENCY_KEY).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(Problem::bad_request("Send one Idempotency-Key header"));
    }
    value
        .to_str()
        .ok()
        .and_then(|text| Uuid::try_parse(text.trim()).ok())
        .map(Some)
        .ok_or_else(|| Problem::bad_request("The Idempotency-Key header must be a UUID"))
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(JSON))
}

pub struct JsonBody {
    pub raw: Bytes,
    pub fields: Map<String, Value>,
}

pub fn wipe(raw: Bytes) {
    if let Ok(mut owned) = raw.try_into_mut() {
        owned.as_mut().zeroize();
    }
}

pub async fn read_json<'a>(
    readers: &Semaphore,
    headers: &HeaderMap,
    body: Body,
) -> Result<JsonBody, Problem<'a>> {
    if !is_json(headers) {
        return Err(Problem::bad_request(
            "The request body must be application/json",
        ));
    }
    let raw = match http::read_body(readers, body, MAX_BODY_BYTES).await {
        Ok(raw) => raw,
        Err(BodyError::Busy) => return Err(Problem::unavailable()),
        Err(BodyError::Timeout) => {
            return Err(Problem::bad_request(
                "The request body did not arrive in time",
            ));
        }
        Err(BodyError::Unreadable) => {
            return Err(Problem::bad_request(
                "The request body is too large or unreadable",
            ));
        }
    };
    match serde_json::from_slice::<Value>(&raw) {
        Ok(Value::Object(fields)) => Ok(JsonBody { raw, fields }),
        Ok(_) | Err(_) => {
            wipe(raw);
            Err(Problem::bad_request(
                "The request body must be a JSON object",
            ))
        }
    }
}

pub fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

pub fn replayed(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(IDEMPOTENCY_REPLAYED, HeaderValue::from_static("true"));
    response
}

pub async fn json_body(headers: &HeaderMap, body: Body) -> Result<Value, Problem<'static>> {
    if !is_json(headers) {
        return Err(Problem::bad_request("The body must be application/json"));
    }
    let bytes = to_bytes(body, MAX_BODY_BYTES)
        .await
        .map_err(|_| Problem::bad_request("The body is too large or could not be read"))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| Problem::bad_request("The body is not valid JSON"))?;
    if !value.is_object() {
        return Err(Problem::bad_request("The body must be a JSON object"));
    }
    Ok(value)
}

pub fn require_if_match(headers: &HeaderMap) -> Result<(), Problem<'static>> {
    if headers.contains_key(header::IF_MATCH) {
        Ok(())
    } else {
        Err(Problem::precondition_required())
    }
}

pub fn if_match(headers: &HeaderMap, current: &str) -> Result<(), Problem<'static>> {
    let mut seen = false;
    for value in headers.get_all(header::IF_MATCH) {
        seen = true;
        let Ok(text) = value.to_str() else {
            continue;
        };
        if text
            .split(',')
            .map(str::trim)
            .any(|candidate| candidate == ANY || candidate == current)
        {
            return Ok(());
        }
    }
    if seen {
        Err(Problem::precondition_failed())
    } else {
        Err(Problem::precondition_required())
    }
}

pub fn store_problem(request_id: RequestId, error: &StoreError, what: &str) -> Response {
    tracing::error!(%request_id, %error, what, "an admin request failed in the store");
    Problem::store(error).respond(request_id)
}

pub fn respond<T: Serialize>(
    request_id: RequestId,
    status: StatusCode,
    body: &T,
    etag: Option<&str>,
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
    if let Some(etag) = etag {
        match HeaderValue::from_str(etag) {
            Ok(value) => {
                response.headers_mut().insert(header::ETAG, value);
            }
            Err(error) => {
                tracing::error!(%error, %request_id, "cannot encode an ETag");
                return Problem::internal().respond(request_id);
            }
        }
    }
    response
}

pub struct DiffRow {
    pub field: String,
    pub before: Value,
    pub after: Value,
}

pub fn admin_event(
    context: &AdminContext,
    request_id: RequestId,
    action: &str,
    target: String,
    diff: Vec<DiffRow>,
    params: Value,
) -> NewAuditEvent {
    let diff: Vec<Value> = diff
        .into_iter()
        .map(|row| json!({"field": row.field, "before": row.before, "after": row.after}))
        .collect();
    NewAuditEvent {
        actor: format!("user:{}", context.user_id),
        action: action.to_owned(),
        target: Some(target),
        details: json!({
            "request_id": request_id.to_string(),
            "diff": diff,
            "params": params,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(header::IF_MATCH, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn if_match_is_strong_and_required() {
        let current = "\"policy-org-3\"";
        assert!(if_match(&headers(&[current]), current).is_ok());
        assert!(if_match(&headers(&["\"a\", \"policy-org-3\""]), current).is_ok());
        assert!(if_match(&headers(&["*"]), current).is_ok());
        assert!(if_match(&headers(&["\"policy-org-2\""]), current).is_err());
        assert!(if_match(&headers(&["W/\"policy-org-3\""]), current).is_err());
        assert!(if_match(&headers(&["policy-org-3"]), current).is_err());
        assert!(if_match(&headers(&[]), current).is_err());
        assert!(require_if_match(&headers(&[])).is_err());
        assert!(require_if_match(&headers(&["\"x\""])).is_ok());
    }

    #[test]
    fn only_json_bodies_are_read() {
        let mut json = HeaderMap::new();
        json.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("Application/JSON; charset=utf-8"),
        );
        assert!(is_json(&json));
        let mut form = HeaderMap::new();
        form.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        assert!(!is_json(&form));
        assert!(!is_json(&HeaderMap::new()));
    }
}
