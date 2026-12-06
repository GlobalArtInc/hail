use std::collections::{BTreeSet, HashSet};

use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use super::AdminState;
use super::audit_log::{self, Actor, Change};
use super::common::{actor, failure_key, respond, signin_of, store_failed};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use super::users::{detail, shown};
use super::wire::{self, IfMatch, etag};
use crate::store::admin_account_order::{self, OrderedAssignment};
use crate::store::{
    OrgScope, StoreError, admin_user_changes, admin_users, sip_admin_accounts,
    sip_admin_assignments,
};

const FIELD: &str = "assignment_ids";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line {
    assignment_id: Uuid,
    account_id: Uuid,
}

enum Applied {
    Done,
    Refused(Problem<'static>),
}

fn parse(body: &Map<String, Value>) -> Result<Vec<Uuid>, Vec<FieldError>> {
    let mut errors: Vec<FieldError> = body
        .keys()
        .filter(|name| name.as_str() != FIELD)
        .map(|name| FieldError::new(name.clone(), FieldErrorCode::UnknownField))
        .collect();
    let mut ids = Vec::new();
    match body.get(FIELD) {
        None => errors.push(FieldError::new(FIELD, FieldErrorCode::Required)),
        Some(Value::Array(items)) => {
            let mut seen = HashSet::new();
            for (index, item) in items.iter().enumerate() {
                match item.as_str().and_then(wire::parse_id) {
                    Some(id) if seen.insert(id) => ids.push(id),
                    _ => errors.push(FieldError::new(
                        format!("{FIELD}.{index}"),
                        FieldErrorCode::Invalid,
                    )),
                }
            }
        }
        Some(_) => errors.push(FieldError::new(FIELD, FieldErrorCode::Invalid)),
    }
    if errors.is_empty() {
        Ok(ids)
    } else {
        Err(errors)
    }
}

fn listed(ids: &[Uuid]) -> Value {
    Value::Array(ids.iter().map(|id| Value::String(id.to_string())).collect())
}

fn mismatch() -> Problem<'static> {
    Problem::conflict(vec![FieldError::new(FIELD, FieldErrorCode::Invalid)])
}

fn same_set(lines: &[Line], ids: &[Uuid]) -> bool {
    let held: BTreeSet<Uuid> = lines.iter().map(|line| line.assignment_id).collect();
    let wanted: BTreeSet<Uuid> = ids.iter().copied().collect();
    held.len() == lines.len() && wanted.len() == ids.len() && held == wanted
}

async fn lines(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Vec<Line>, StoreError> {
    let rows = admin_users::accounts(&mut *connection, scope, user_id).await?;
    Ok(shown(rows)
        .into_iter()
        .map(|row| Line {
            assignment_id: row.assignment_id,
            account_id: row.account_id,
        })
        .collect())
}

fn moves(ids: &[Uuid], locked: &[OrderedAssignment]) -> Vec<(OrderedAssignment, i32)> {
    ids.iter()
        .enumerate()
        .filter_map(|(index, id)| {
            let position = i32::try_from(index + 1).unwrap_or(i32::MAX);
            locked
                .iter()
                .find(|row| row.id == *id)
                .filter(|row| row.position != position)
                .map(|row| (*row, position))
        })
        .collect()
}

async fn apply(
    connection: &mut PgConnection,
    scope: &OrgScope,
    actor: &Actor,
    user_id: Uuid,
    given: &IfMatch,
    ids: &[Uuid],
) -> Result<Applied, StoreError> {
    let Some(user) = admin_account_order::lock_user(&mut *connection, scope, user_id).await? else {
        return Ok(Applied::Refused(Problem::not_found()));
    };
    if !given.matches(&etag("user", user_id, user.version)) {
        return Ok(Applied::Refused(Problem::precondition_failed()));
    }
    let seen = lines(&mut *connection, scope, user_id).await?;
    if !same_set(&seen, ids) {
        return Ok(Applied::Refused(mismatch()));
    }
    let accounts: BTreeSet<Uuid> = seen.iter().map(|line| line.account_id).collect();
    let accounts: Vec<Uuid> = accounts.into_iter().collect();
    let held = admin_account_order::lock_accounts(&mut *connection, scope, &accounts).await?;
    let mut assignments: Vec<Uuid> = seen.iter().map(|line| line.assignment_id).collect();
    assignments.sort();
    let locked =
        admin_account_order::lock_assignments(&mut *connection, scope, &assignments).await?;
    let current = lines(&mut *connection, scope, user_id).await?;
    if held.len() != accounts.len() || locked.len() != assignments.len() || !same_set(&current, ids)
    {
        return Ok(Applied::Refused(mismatch()));
    }
    let before: Vec<Uuid> = current.iter().map(|line| line.assignment_id).collect();
    if before == ids {
        return Ok(Applied::Done);
    }
    let moved = moves(ids, &locked);
    let mut touched: BTreeSet<Uuid> = BTreeSet::new();
    for (row, position) in &moved {
        sip_admin_assignments::set_position(&mut *connection, scope, row.id, *position).await?;
        touched.insert(row.account_id);
    }
    for account_id in touched {
        sip_admin_accounts::bump(&mut *connection, scope, account_id).await?;
    }
    admin_user_changes::bump_user(&mut *connection, scope, user_id).await?;
    audit_log::record(
        connection,
        scope,
        actor,
        Change::new(
            audit_log::ACCOUNT_ORDER_UPDATED,
            audit_log::user_target(user_id),
        )
        .param("user", user.name)
        .field(FIELD, listed(&before), listed(ids)),
    )
    .await?;
    Ok(Applied::Done)
}

pub async fn set(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(set_order(&state, request_id, &context, &id, request).await)
}

async fn set_order(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, body) = request.into_parts();
    let given = IfMatch::require(&parts.headers).map_err(|problem| reject(problem, request_id))?;
    let body = wire::read_json(&state.services.readers, &parts.headers, body)
        .await
        .map_err(|problem| reject(problem, request_id))?;
    let ids =
        parse(&body.fields).map_err(|errors| reject(Problem::validation(errors), request_id))?;
    let actor = actor(state, context, &parts);
    let signin = signin_of(state, request_id)?;
    let scope = &context.scope;
    let key = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    match apply(&mut tx, scope, &actor, id, &given, &ids)
        .await
        .map_err(failed)?
    {
        Applied::Done => {}
        Applied::Refused(problem) => return Err(reject(problem, request_id)),
    }
    let Some(detail) = detail(state, &mut tx, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(failed(StoreError::NotFound));
    };
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = detail.user.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &detail,
        Some(&etag),
        request_id,
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fields(body: Value) -> Vec<(String, String)> {
        parse(body.as_object().unwrap())
            .unwrap_err()
            .into_iter()
            .map(|error| (error.field, error.code.to_string()))
            .collect()
    }

    #[test]
    fn ids_must_be_hyphenated_uuids_named_once() {
        let a = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7d";
        let b = "0190f6a2-6c55-7a3c-8c2d-1f3e4b5a6c7e";
        let ids = parse(json!({ "assignment_ids": [b, a] }).as_object().unwrap()).unwrap();
        assert_eq!(
            ids,
            [Uuid::parse_str(b).unwrap(), Uuid::parse_str(a).unwrap()]
        );
        assert!(
            parse(json!({ "assignment_ids": [] }).as_object().unwrap())
                .unwrap()
                .is_empty()
        );
        let invalid = |field: &str| vec![(field.to_owned(), "invalid".to_owned())];
        assert_eq!(
            fields(json!({ "assignment_ids": [a, b, a] })),
            invalid("assignment_ids.2")
        );
        assert_eq!(
            fields(json!({ "assignment_ids": [a, "0190f6a26c557a3c8c2d1f3e4b5a6c7d"] })),
            invalid("assignment_ids.1")
        );
        assert_eq!(
            fields(json!({ "assignment_ids": [7] })),
            invalid("assignment_ids.0")
        );
        assert_eq!(
            fields(json!({ "assignment_ids": a })),
            invalid("assignment_ids")
        );
        assert_eq!(
            fields(json!({})),
            vec![("assignment_ids".to_owned(), "required".to_owned())]
        );
        assert_eq!(
            fields(json!({ "assignment_ids": [], "position": 1 })),
            vec![("position".to_owned(), "unknown".to_owned())]
        );
    }

    #[test]
    fn only_rows_whose_position_changes_move() {
        let id = |n: u128| Uuid::from_u128(n);
        let row = |n: u128, position: i32| OrderedAssignment {
            id: id(n),
            account_id: id(n + 100),
            position,
        };
        let locked = [row(1, 1), row(2, 2), row(3, 7)];
        let moved = moves(&[id(2), id(1), id(3)], &locked);
        assert_eq!(moved, vec![(row(2, 2), 1), (row(1, 1), 2), (row(3, 7), 3)]);
        assert_eq!(moves(&[id(1), id(2)], &[row(1, 1), row(2, 2)]), vec![]);
        let line = |n: u128| Line {
            assignment_id: id(n),
            account_id: id(n + 100),
        };
        assert!(same_set(&[line(1), line(2)], &[id(2), id(1)]));
        assert!(!same_set(&[line(1), line(2)], &[id(1)]));
        assert!(!same_set(&[line(1)], &[id(1), id(3)]));
    }
}
