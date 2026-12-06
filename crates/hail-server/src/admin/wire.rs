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

pub trait TagId {
    fn tag(&self) -> String;
}

impl TagId for Uuid {
    fn tag(&self) -> String {
        self.simple().to_string()
    }
}

impl TagId for &str {
    fn tag(&self) -> String {
        (*self).to_owned()
    }
}

pub fn etag(kind: &str, id: impl TagId, version: i64) -> String {
    format!("\"{kind}-{}-{version}\"", id.tag())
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

pub fn path_id(path: Result<Path<String>, PathRejection>) -> Option<Uuid> {
    path.ok().and_then(|Path(text)| parse_id(&text))
}

pub fn parse_id(text: &str) -> Option<Uuid> {
    if text.len() != uuid::fmt::Hyphenated::LENGTH {
        return None;
    }
    Uuid::try_parse(text).ok()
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfMatch(Vec<String>);

impl IfMatch {
    pub fn require<'a>(headers: &HeaderMap) -> Result<IfMatch, Problem<'a>> {
        let mut seen = false;
        let mut tags = Vec::new();
        for value in headers.get_all(header::IF_MATCH) {
            seen = true;
            if let Ok(text) = value.to_str() {
                tags.extend(
                    text.split(',')
                        .map(str::trim)
                        .filter(|tag| !tag.is_empty())
                        .map(str::to_owned),
                );
            }
        }
        if seen {
            Ok(IfMatch(tags))
        } else {
            Err(Problem::precondition_required())
        }
    }

    pub fn matches(&self, current: &str) -> bool {
        self.0.iter().any(|tag| tag == ANY || tag == current)
    }

    pub fn check<'a>(&self, current: &str) -> Result<(), Problem<'a>> {
        if self.matches(current) {
            Ok(())
        } else {
            Err(Problem::precondition_failed())
        }
    }
}

pub fn require_if_match<'a>(headers: &HeaderMap) -> Result<(), Problem<'a>> {
    IfMatch::require(headers).map(drop)
}

pub fn if_match<'a>(headers: &HeaderMap, current: &str) -> Result<(), Problem<'a>> {
    IfMatch::require(headers)?.check(current)
}

pub fn store_problem(request_id: RequestId, error: &StoreError, what: &str) -> Response {
    tracing::error!(%request_id, %error, what, "an admin request failed in the store");
    Problem::store(error).respond(request_id)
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

    fn headers(name: &'static str, values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(name, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    fn status(problem: Problem<'_>) -> StatusCode {
        problem.respond(RequestId::new()).status()
    }

    #[test]
    fn if_match_follows_rfc_9110() {
        let current = "\"user-1-3\"";
        let check = |values: &[&str]| if_match(&headers("if-match", values), current);
        for fresh in [
            &[current][..],
            &["\"a\", \"user-1-3\""],
            &["\"a\"", "\"user-1-3\""],
            &["*"],
            &["\"a\", *"],
        ] {
            assert!(check(fresh).is_ok(), "{fresh:?}");
        }
        for stale in [
            &["\"user-1-2\""][..],
            &["W/\"user-1-3\""],
            &["user-1-3"],
            &[""],
            &["\"a\"", "W/\"user-1-3\""],
        ] {
            assert_eq!(
                status(check(stale).unwrap_err()),
                StatusCode::PRECONDITION_FAILED,
                "{stale:?}"
            );
        }
        assert_eq!(
            status(check(&[]).unwrap_err()),
            StatusCode::PRECONDITION_REQUIRED
        );
        assert!(require_if_match(&headers("if-match", &["\"x\""])).is_ok());
        let mut opaque = HeaderMap::new();
        opaque.insert(
            header::IF_MATCH,
            HeaderValue::from_bytes(b"\"\xff\"").unwrap(),
        );
        assert_eq!(
            status(if_match(&opaque, current).unwrap_err()),
            StatusCode::PRECONDITION_FAILED
        );
    }

    #[test]
    fn etags_name_the_kind_the_id_and_the_version() {
        let id = Uuid::parse_str("0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d").unwrap();
        assert_eq!(
            etag("user", id, 3),
            "\"user-0190f6a26c557a3c8c2d1f3e4b5a6c7d-3\""
        );
        assert_eq!(etag("method", "local", 0), "\"method-local-0\"");
    }

    #[test]
    fn idempotency_keys_are_single_uuids() {
        let name = "idempotency-key";
        assert_eq!(idempotency_key(&headers(name, &[])).unwrap(), None);
        let key = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d";
        assert_eq!(
            idempotency_key(&headers(name, &[key])).unwrap(),
            Some(Uuid::parse_str(key).unwrap())
        );
        for bad in [&["again"][..], &[key, key]] {
            assert_eq!(
                status(idempotency_key(&headers(name, bad)).unwrap_err()),
                StatusCode::BAD_REQUEST
            );
        }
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
