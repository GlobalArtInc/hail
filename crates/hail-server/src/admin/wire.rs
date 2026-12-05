use axum::body::{Body, Bytes};
use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tokio::sync::Semaphore;
use uuid::Uuid;
use zeroize::Zeroize;

use super::problem::{FieldCode, FieldError, Problem, RequestId};
use crate::http::{self, BodyError};

pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
pub const IDEMPOTENCY_REPLAYED: HeaderName = HeaderName::from_static("idempotency-replayed");
const JSON: &str = "application/json";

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

pub struct Fields {
    prefix: String,
    map: Map<String, Value>,
    errors: Vec<FieldError>,
}

impl Fields {
    pub fn new(map: Map<String, Value>) -> Fields {
        Fields {
            prefix: String::new(),
            map,
            errors: Vec::new(),
        }
    }

    pub fn path(&self, name: &str) -> String {
        format!("{}{name}", self.prefix)
    }

    pub fn fail(&mut self, name: &str, code: FieldCode) {
        let field = self.path(name);
        self.errors.push(FieldError::new(field, code));
    }

    fn present(&mut self, name: &str) -> Option<Value> {
        let value = self.map.remove(name);
        if value.is_none() {
            self.fail(name, FieldCode::Required);
        }
        value
    }

    pub fn has(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }

    pub fn text(&mut self, name: &str, max_chars: usize) -> Option<String> {
        match self.present(name)? {
            Value::String(text) => self.checked_text(name, text, max_chars),
            _ => {
                self.fail(name, FieldCode::Invalid);
                None
            }
        }
    }

    pub fn nullable_text(&mut self, name: &str, max_chars: usize) -> Option<Option<String>> {
        match self.present(name)? {
            Value::Null => Some(None),
            Value::String(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Some(None);
                }
                let trimmed = trimmed.to_owned();
                self.checked_text(name, trimmed, max_chars).map(Some)
            }
            _ => {
                self.fail(name, FieldCode::Invalid);
                None
            }
        }
    }

    fn checked_text(&mut self, name: &str, text: String, max_chars: usize) -> Option<String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.fail(name, FieldCode::Required);
            return None;
        }
        if trimmed.chars().count() > max_chars {
            self.fail(name, FieldCode::TooLong);
            return None;
        }
        if has_control(trimmed) {
            self.fail(name, FieldCode::Invalid);
            return None;
        }
        Some(trimmed.to_owned())
    }

    pub fn secret(
        &mut self,
        name: &str,
        max_bytes: usize,
        required: bool,
    ) -> Option<Option<Secret>> {
        let Some(value) = self.map.remove(name) else {
            if required {
                self.fail(name, FieldCode::Required);
                return None;
            }
            return Some(None);
        };
        let Value::String(text) = value else {
            self.fail(name, FieldCode::Invalid);
            return None;
        };
        let secret = Secret::new(text);
        let code = if secret.expose().is_empty() {
            FieldCode::Required
        } else if secret.expose().len() > max_bytes {
            FieldCode::TooLong
        } else if has_control(secret.expose()) {
            FieldCode::Invalid
        } else {
            return Some(Some(secret));
        };
        self.fail(name, code);
        None
    }

    pub fn boolean(&mut self, name: &str) -> Option<bool> {
        match self.present(name)? {
            Value::Bool(value) => Some(value),
            _ => {
                self.fail(name, FieldCode::Invalid);
                None
            }
        }
    }

    pub fn integer(&mut self, name: &str, min: i64, max: i64) -> Option<i64> {
        let value = self.present(name)?;
        self.ranged(name, &value, min, max)
    }

    pub fn nullable_integer(&mut self, name: &str, min: i64, max: i64) -> Option<Option<i64>> {
        match self.present(name)? {
            Value::Null => Some(None),
            value => self.ranged(name, &value, min, max).map(Some),
        }
    }

    pub fn optional_integer(&mut self, name: &str, min: i64, max: i64) -> Option<Option<i64>> {
        if !self.has(name) {
            return Some(None);
        }
        self.integer(name, min, max).map(Some)
    }

    fn ranged(&mut self, name: &str, value: &Value, min: i64, max: i64) -> Option<i64> {
        let Some(number) = value.as_i64() else {
            let code = if value.is_number() {
                FieldCode::OutOfRange
            } else {
                FieldCode::Invalid
            };
            self.fail(name, code);
            return None;
        };
        if number < min || number > max {
            self.fail(name, FieldCode::OutOfRange);
            return None;
        }
        Some(number)
    }

    pub fn choice<T: DeserializeOwned>(&mut self, name: &str) -> Option<T> {
        let value = self.present(name)?;
        match serde_json::from_value(value) {
            Ok(choice) => Some(choice),
            Err(_) => {
                self.fail(name, FieldCode::Invalid);
                None
            }
        }
    }

    pub fn texts(&mut self, name: &str, max_items: usize) -> Option<Vec<(String, String)>> {
        let Value::Array(items) = self.present(name)? else {
            self.fail(name, FieldCode::Invalid);
            return None;
        };
        if items.len() > max_items {
            self.fail(name, FieldCode::TooLong);
            return None;
        }
        let mut texts = Vec::with_capacity(items.len());
        let mut valid = true;
        for (index, item) in items.into_iter().enumerate() {
            let field = format!("{name}.{index}");
            match item {
                Value::String(text) => texts.push((field, text.trim().to_owned())),
                _ => {
                    self.fail(&field, FieldCode::Invalid);
                    valid = false;
                }
            }
        }
        valid.then_some(texts)
    }

    pub fn object(&mut self, name: &str) -> Option<Fields> {
        match self.present(name)? {
            Value::Object(map) => Some(Fields {
                prefix: format!("{}{name}.", self.prefix),
                map,
                errors: Vec::new(),
            }),
            _ => {
                self.fail(name, FieldCode::Invalid);
                None
            }
        }
    }

    pub fn absorb(&mut self, child: Fields) {
        let errors = child.into_errors();
        self.errors.extend(errors);
    }

    pub fn into_errors(mut self) -> Vec<FieldError> {
        let mut unknown: Vec<String> = self.map.keys().cloned().collect();
        unknown.sort();
        for name in unknown {
            self.fail(&name, FieldCode::Unknown);
        }
        self.map.clear();
        self.errors
    }

    pub fn finish<'a, T>(self, value: Option<T>) -> Result<T, Problem<'a>> {
        let errors = self.into_errors();
        match value {
            Some(value) if errors.is_empty() => Ok(value),
            _ => Err(Problem::validation(errors)),
        }
    }
}

pub fn replayed(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(IDEMPOTENCY_REPLAYED, HeaderValue::from_static("true"));
    response
}
