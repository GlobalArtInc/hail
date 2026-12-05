use std::ops::RangeInclusive;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use hail_proto::admin::{AdminAuthMethod, AdminAuthMethodList, PasswordSettings};
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde_json::{Map, Value, json};

use super::AdminState;
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{
    DiffRow, admin_event, field_error, if_match, json_body, require_if_match, respond,
    store_problem,
};
use crate::passwords::method::{self, LOCKOUT_AFTER, LOCKOUT_MINUTES, MIN_LENGTH};
use crate::store::auth_methods::{self, DEFAULT_METHOD_KIND, MethodRow, VersionedMethod};
use crate::store::{OrgScope, StoreError, audit};

pub const METHODS_PATH: &str = "/api/v1/admin/auth-methods";
pub const METHOD_PATH: &str = "/api/v1/admin/auth-methods/{id}";
pub const ORDER_PATH: &str = "/api/v1/admin/auth-methods/order";
const METHOD_UPDATED: &str = "method.updated";
const ORDER_UPDATED: &str = "auth_method_order.updated";
const MAX_LABEL_CHARS: usize = 100;
const MAX_METHODS: usize = 100;

#[derive(Debug, Clone, PartialEq, Default)]
struct Change {
    enabled: Option<bool>,
    label: Option<String>,
    settings: Option<PasswordSettings>,
}

fn etag(id: &str, version: i64) -> String {
    format!("\"method-{id}-{version}\"")
}

fn is_password(row: &MethodRow) -> bool {
    row.kind == DEFAULT_METHOD_KIND
}

fn settings_of(row: &MethodRow, defaults: PasswordSettings) -> Option<PasswordSettings> {
    is_password(row).then(|| method::read(&row.config, defaults))
}

fn body_of(method: &VersionedMethod, defaults: PasswordSettings) -> AdminAuthMethod {
    AdminAuthMethod {
        id: method.row.id.clone(),
        method_type: method.row.kind.clone(),
        label: method.row.label.clone(),
        enabled: method.row.enabled,
        position: method.row.position,
        user_count: u64::try_from(method.user_count).unwrap_or(0),
        settings: settings_of(&method.row, defaults),
        etag: etag(&method.row.id, method.version),
    }
}

fn ranged(
    settings: &Map<String, Value>,
    name: &str,
    range: &RangeInclusive<u32>,
    errors: &mut Vec<FieldError>,
) -> u32 {
    let field = format!("settings.{name}");
    match settings.get(name) {
        None | Some(Value::Null) => {
            errors.push(field_error(field, FieldErrorCode::Required));
            0
        }
        Some(Value::Number(number)) => match number
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| range.contains(value))
        {
            Some(value) => value,
            None => {
                errors.push(field_error(field, FieldErrorCode::OutOfRange));
                0
            }
        },
        Some(_) => {
            errors.push(field_error(field, FieldErrorCode::Invalid));
            0
        }
    }
}

fn parse_settings(value: &Value, errors: &mut Vec<FieldError>) -> Option<PasswordSettings> {
    let Value::Object(settings) = value else {
        errors.push(field_error("settings", FieldErrorCode::Invalid));
        return None;
    };
    for name in settings.keys() {
        if !["min_length", "lockout_after", "lockout_minutes"].contains(&name.as_str()) {
            errors.push(field_error(
                format!("settings.{name}"),
                FieldErrorCode::UnknownField,
            ));
        }
    }
    let before = errors.len();
    let parsed = PasswordSettings {
        min_length: ranged(settings, "min_length", &MIN_LENGTH, errors),
        lockout_after: ranged(settings, "lockout_after", &LOCKOUT_AFTER, errors),
        lockout_minutes: ranged(settings, "lockout_minutes", &LOCKOUT_MINUTES, errors),
    };
    (errors.len() == before).then_some(parsed)
}

fn parse_change(body: &Map<String, Value>) -> Result<Change, Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut change = Change::default();
    for (name, value) in body {
        match name.as_str() {
            "enabled" => match value {
                Value::Bool(enabled) => change.enabled = Some(*enabled),
                _ => errors.push(field_error("enabled", FieldErrorCode::Invalid)),
            },
            "label" => match value.as_str().map(str::trim) {
                Some("") => errors.push(field_error("label", FieldErrorCode::Required)),
                Some(label) if label.chars().count() > MAX_LABEL_CHARS => {
                    errors.push(field_error("label", FieldErrorCode::TooLong))
                }
                Some(label) if label.chars().any(char::is_control) => {
                    errors.push(field_error("label", FieldErrorCode::Invalid))
                }
                Some(label) => change.label = Some(label.to_owned()),
                None => errors.push(field_error("label", FieldErrorCode::Invalid)),
            },
            "settings" => change.settings = parse_settings(value, &mut errors),
            other => errors.push(field_error(other, FieldErrorCode::UnknownField)),
        }
    }
    if errors.is_empty() {
        Ok(change)
    } else {
        Err(errors)
    }
}

fn audited(row: &MethodRow, defaults: PasswordSettings) -> Vec<(&'static str, Value)> {
    let mut fields = vec![("enabled", json!(row.enabled)), ("label", json!(row.label))];
    if let Some(settings) = settings_of(row, defaults) {
        fields.push(("min_length", json!(settings.min_length)));
        fields.push(("lockout_after", json!(settings.lockout_after)));
        fields.push(("lockout_minutes", json!(settings.lockout_minutes)));
    }
    fields
}

fn diff(before: &MethodRow, after: &MethodRow, defaults: PasswordSettings) -> Vec<DiffRow> {
    audited(before, defaults)
        .into_iter()
        .zip(audited(after, defaults))
        .filter(|(old, new)| old.1 != new.1)
        .map(|(old, new)| DiffRow {
            field: old.0.to_owned(),
            before: old.1,
            after: new.1,
        })
        .collect()
}

async fn listed(state: &AdminState, scope: &OrgScope) -> Result<AdminAuthMethodList, StoreError> {
    let methods = auth_methods::list_versioned(state.tokens.pool(), scope).await?;
    Ok(AdminAuthMethodList {
        items: methods
            .iter()
            .map(|method| body_of(method, state.password_defaults))
            .collect(),
    })
}

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
) -> Response {
    match listed(&state, &context.scope).await {
        Ok(list) => respond(request_id, StatusCode::OK, &list, None),
        Err(error) => store_problem(request_id, &error, "list sign-in methods"),
    }
}

enum Updated {
    Done(AdminAuthMethod),
    Refused(Problem<'static>),
}

async fn apply(
    state: &AdminState,
    context: &AdminContext,
    request_id: RequestId,
    id: &str,
    headers: &HeaderMap,
    change: &Change,
) -> Result<Updated, StoreError> {
    let scope = &context.scope;
    let defaults = state.password_defaults;
    let mut tx = state.tokens.pool().begin().await?;
    let rows = auth_methods::lock_all(&mut tx, scope).await?;
    let Some(current) = rows.iter().find(|row| row.id == id).cloned() else {
        return Ok(Updated::Refused(Problem::not_found()));
    };
    let version = auth_methods::version_of(&mut tx, scope, id).await?;
    if let Err(problem) = if_match(headers, &etag(id, version)) {
        return Ok(Updated::Refused(problem));
    }
    if change.settings.is_some() && !is_password(&current) {
        let errors = vec![field_error("settings", FieldErrorCode::Invalid)];
        return Ok(Updated::Refused(Problem::validation(errors)));
    }
    let enabled_others = rows
        .iter()
        .filter(|row| row.enabled && row.id != current.id)
        .count();
    if change.enabled == Some(false) && current.enabled && enabled_others == 0 {
        return Ok(Updated::Refused(Problem::last_auth_method()));
    }
    let mut next = current.clone();
    if let Some(enabled) = change.enabled {
        next.enabled = enabled;
    }
    if let Some(label) = &change.label {
        next.label.clone_from(label);
    }
    if let Some(settings) = change.settings {
        next.config = method::write(&current.config, settings);
    }
    let rows_changed = diff(&current, &next, defaults);
    if !rows_changed.is_empty() {
        auth_methods::save(&mut tx, scope, &next).await?;
        let event = admin_event(
            context,
            request_id,
            METHOD_UPDATED,
            format!("auth_method:{id}"),
            rows_changed,
            json!({}),
        );
        audit::append(&mut *tx, scope, &event).await?;
    }
    let saved = auth_methods::list_versioned(&mut *tx, scope)
        .await?
        .into_iter()
        .find(|method| method.row.id == id)
        .ok_or(StoreError::NotFound)?;
    tx.commit().await?;
    Ok(Updated::Done(body_of(&saved, defaults)))
}

pub async fn update(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if let Err(problem) = require_if_match(&headers) {
        return problem.respond(request_id);
    }
    let value = match json_body(&headers, body).await {
        Ok(value) => value,
        Err(problem) => return problem.respond(request_id),
    };
    let Value::Object(map) = value else {
        return Problem::bad_request("The body must be a JSON object").respond(request_id);
    };
    let change = match parse_change(&map) {
        Ok(change) => change,
        Err(errors) => return Problem::validation(errors).respond(request_id),
    };
    match apply(&state, &context, request_id, &id, &headers, &change).await {
        Ok(Updated::Done(method)) => {
            let etag = method.etag.clone();
            respond(request_id, StatusCode::OK, &method, Some(&etag))
        }
        Ok(Updated::Refused(problem)) => problem.respond(request_id),
        Err(error) => store_problem(request_id, &error, "update a sign-in method"),
    }
}

fn parse_order(body: &Map<String, Value>) -> Result<Vec<String>, Vec<FieldError>> {
    let mut errors: Vec<FieldError> = body
        .keys()
        .filter(|name| name.as_str() != "method_ids")
        .map(|name| field_error(name.clone(), FieldErrorCode::UnknownField))
        .collect();
    let ids = match body.get("method_ids") {
        None => {
            errors.push(field_error("method_ids", FieldErrorCode::Required));
            Vec::new()
        }
        Some(Value::Array(items)) if items.len() <= MAX_METHODS => items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item.as_str() {
                Some(id) => Some(id.to_owned()),
                None => {
                    errors.push(field_error(
                        format!("method_ids.{index}"),
                        FieldErrorCode::Invalid,
                    ));
                    None
                }
            })
            .collect(),
        Some(Value::Array(_)) => {
            errors.push(field_error("method_ids", FieldErrorCode::TooLong));
            Vec::new()
        }
        Some(_) => {
            errors.push(field_error("method_ids", FieldErrorCode::Invalid));
            Vec::new()
        }
    };
    if errors.is_empty() {
        Ok(ids)
    } else {
        Err(errors)
    }
}

async fn reorder(
    state: &AdminState,
    context: &AdminContext,
    request_id: RequestId,
    ids: &[String],
) -> Result<Result<AdminAuthMethodList, Problem<'static>>, StoreError> {
    let scope = &context.scope;
    let mut tx = state.tokens.pool().begin().await?;
    let rows = auth_methods::lock_all(&mut tx, scope).await?;
    let mut sorted_request: Vec<&String> = ids.iter().collect();
    sorted_request.sort();
    sorted_request.dedup();
    let mut known: Vec<&String> = rows.iter().map(|row| &row.id).collect();
    known.sort();
    if sorted_request.len() != ids.len() || sorted_request != known {
        let errors = vec![field_error("method_ids", FieldErrorCode::Invalid)];
        return Ok(Err(Problem::validation(errors)));
    }
    let mut before: Vec<&MethodRow> = rows.iter().collect();
    before.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    let before: Vec<Value> = before.iter().map(|row| json!(row.id)).collect();
    let mut changed = false;
    for (index, id) in ids.iter().enumerate() {
        let position = i32::try_from(index + 1).unwrap_or(i32::MAX);
        if let Some(row) = rows.iter().find(|row| &row.id == id)
            && row.position != position
        {
            let mut next = row.clone();
            next.position = position;
            auth_methods::save(&mut tx, scope, &next).await?;
            changed = true;
        }
    }
    if changed {
        let event = admin_event(
            context,
            request_id,
            ORDER_UPDATED,
            "auth_methods".to_owned(),
            vec![DiffRow {
                field: "method_ids".to_owned(),
                before: Value::Array(before),
                after: json!(ids),
            }],
            json!({}),
        );
        audit::append(&mut *tx, scope, &event).await?;
    }
    let methods = auth_methods::list_versioned(&mut *tx, scope).await?;
    tx.commit().await?;
    Ok(Ok(AdminAuthMethodList {
        items: methods
            .iter()
            .map(|method| body_of(method, state.password_defaults))
            .collect(),
    }))
}

pub async fn order(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match json_body(&headers, body).await {
        Ok(value) => value,
        Err(problem) => return problem.respond(request_id),
    };
    let Value::Object(map) = value else {
        return Problem::bad_request("The body must be a JSON object").respond(request_id);
    };
    let ids = match parse_order(&map) {
        Ok(ids) => ids,
        Err(errors) => return Problem::validation(errors).respond(request_id),
    };
    match reorder(&state, &context, request_id, &ids).await {
        Ok(Ok(list)) => respond(request_id, StatusCode::OK, &list, None),
        Ok(Err(problem)) => problem.respond(request_id),
        Err(error) => store_problem(request_id, &error, "order sign-in methods"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(body: Value) -> Result<Change, Vec<FieldError>> {
        parse_change(body.as_object().unwrap())
    }

    fn fields(errors: Vec<FieldError>) -> Vec<(String, String)> {
        errors
            .into_iter()
            .map(|error| (error.field, error.code.to_string()))
            .collect()
    }

    #[test]
    fn password_settings_are_checked_against_their_ranges() {
        let ok = change(
            json!({"settings": {"min_length": 8, "lockout_after": 100, "lockout_minutes": 1440}}),
        )
        .unwrap();
        assert_eq!(ok.settings.unwrap().min_length, 8);
        for (settings, field, code) in [
            (
                json!({"min_length": 7, "lockout_after": 3, "lockout_minutes": 1}),
                "settings.min_length",
                "out_of_range",
            ),
            (
                json!({"min_length": 129, "lockout_after": 3, "lockout_minutes": 1}),
                "settings.min_length",
                "out_of_range",
            ),
            (
                json!({"min_length": 12, "lockout_after": 2, "lockout_minutes": 1}),
                "settings.lockout_after",
                "out_of_range",
            ),
            (
                json!({"min_length": 12, "lockout_after": 3, "lockout_minutes": 1441}),
                "settings.lockout_minutes",
                "out_of_range",
            ),
            (
                json!({"min_length": "12", "lockout_after": 3, "lockout_minutes": 1}),
                "settings.min_length",
                "invalid",
            ),
            (
                json!({"lockout_after": 3, "lockout_minutes": 1}),
                "settings.min_length",
                "required",
            ),
            (
                json!({"min_length": 12, "lockout_after": 3, "lockout_minutes": 1, "bind_password": "x"}),
                "settings.bind_password",
                "unknown",
            ),
        ] {
            let errors = fields(change(json!({ "settings": settings })).unwrap_err());
            assert!(
                errors.contains(&(field.to_owned(), code.to_owned())),
                "{settings}: {errors:?}"
            );
        }
    }

    #[test]
    fn labels_and_unknown_members_are_refused() {
        assert_eq!(
            change(json!({"label": "  Staff  "}))
                .unwrap()
                .label
                .unwrap(),
            "Staff"
        );
        for (body, field, code) in [
            (json!({"label": "   "}), "label", "required"),
            (json!({"label": "x".repeat(101)}), "label", "too_long"),
            (json!({"label": 5}), "label", "invalid"),
            (json!({"enabled": "no"}), "enabled", "invalid"),
            (json!({"position": 1}), "position", "unknown"),
        ] {
            let errors = fields(change(body.clone()).unwrap_err());
            assert_eq!(errors, vec![(field.to_owned(), code.to_owned())], "{body}");
        }
    }

    #[test]
    fn only_password_methods_expose_settings_and_never_their_config() {
        let defaults = PasswordSettings {
            min_length: 12,
            lockout_after: 10,
            lockout_minutes: 15,
        };
        let method = |kind: &str| VersionedMethod {
            row: MethodRow {
                id: "m".to_owned(),
                kind: kind.to_owned(),
                label: "M".to_owned(),
                enabled: true,
                position: 1,
                config: json!({"min_length": 20, "client_secret": "s3cret-value"}),
            },
            version: 2,
            user_count: 3,
        };
        let password = serde_json::to_string(&body_of(&method("password"), defaults)).unwrap();
        assert!(password.contains("\"min_length\":20"), "{password}");
        let other = serde_json::to_string(&body_of(&method("oidc"), defaults)).unwrap();
        assert!(other.contains("\"settings\":null"), "{other}");
        for text in [password, other] {
            assert!(!text.contains("s3cret-value"), "{text}");
            assert!(!text.contains("client_secret"), "{text}");
        }
    }
}
