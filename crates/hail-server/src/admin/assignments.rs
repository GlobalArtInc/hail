use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use hail_proto::admin::AssigneeType;
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::AdminState;
use super::call::{Call, Doing, Outcome, Refusal, params};
use super::fields::Fields;
use super::guard::AdminContext;
use super::idempotency::Idempotency;
use super::problem::{Problem, RequestId};
use super::sip_account_views::{ASSIGNMENT_KIND, account_etag, assignment_view};
use super::sip_rules::MAX_POSITION;
use super::wire::{
    Precondition, etag, idempotency_key, json_response, matches, parse_id, path_id, read_json,
};
use crate::store::assignments::AssignmentTarget;
use crate::store::{StoreError, audit, sip_admin_accounts, sip_admin_assignments};

struct NewAssignment {
    target: AssignmentTarget,
    position: Option<i32>,
}

fn position(value: Option<i64>) -> Option<i32> {
    value.and_then(|value| i32::try_from(value).ok())
}

fn parse_new(map: Map<String, Value>) -> Result<NewAssignment, Problem<'static>> {
    let mut f = Fields::new(map);
    let target = f.object("assignee").and_then(|mut assignee| {
        let kind = assignee.choice::<AssigneeType>("type");
        let id = assignee.text("id", 64).and_then(|text| {
            let id = parse_id(&text);
            if id.is_none() {
                assignee.fail("id", FieldErrorCode::Invalid);
            }
            id
        });
        f.absorb(assignee);
        match (kind?, id?) {
            (AssigneeType::User, id) => Some(AssignmentTarget::User(id)),
            (AssigneeType::Group, id) => Some(AssignmentTarget::Group(id)),
        }
    });
    let given = f.optional_integer("position", 1, MAX_POSITION);
    let value = (|| {
        Some(NewAssignment {
            target: target?,
            position: given?.map(|value| position(Some(value))).unwrap_or(None),
        })
    })();
    f.finish(value)
}

fn parse_position(map: Map<String, Value>) -> Result<i32, Problem<'static>> {
    let mut f = Fields::new(map);
    let value = position(f.integer("position", 1, MAX_POSITION));
    f.finish(value)
}

fn target(id: Uuid) -> String {
    format!("{ASSIGNMENT_KIND}:{id}")
}

fn assignee_id(target: AssignmentTarget) -> String {
    match target {
        AssignmentTarget::User(id) | AssignmentTarget::Group(id) => id.to_string(),
    }
}

fn not_found() -> Refusal {
    Refusal::Problem(Problem::not_found())
}

fn stale() -> Refusal {
    Refusal::Problem(Problem::precondition_failed())
}

async fn account_name(
    tx: &mut sqlx::PgConnection,
    call: &Call,
    account_id: Uuid,
) -> Result<String, Refusal> {
    let row = sip_admin_accounts::find(&mut *tx, call.scope(), account_id)
        .await
        .doing("read a SIP account")?
        .ok_or_else(not_found)?;
    Ok(row.display_name.unwrap_or(row.aor))
}

pub async fn create(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let call = Call::new(state, request_id, context, &parts);
    let Some(account_id) = path_id(path) else {
        return call.refuse(Problem::not_found());
    };
    let given = match Precondition::require(&parts.headers) {
        Ok(given) => given,
        Err(problem) => return call.refuse(problem),
    };
    let key = match idempotency_key(&parts.headers) {
        Ok(key) => key,
        Err(problem) => return call.refuse(problem),
    };
    let body = match read_json(&call.state.services.readers, &parts.headers, body).await {
        Ok(body) => body,
        Err(problem) => return call.refuse(problem),
    };
    let idempotency = key.map(|key| {
        Idempotency::new(
            &call.context,
            key,
            &parts.method,
            parts.uri.path(),
            &body.raw,
        )
    });
    let input = match parse_new(body.fields) {
        Ok(input) => input,
        Err(problem) => return call.refuse(problem),
    };
    call.finish(create_in(&call, account_id, &given, &input, idempotency.as_ref()).await)
}

async fn create_in(
    call: &Call,
    account_id: Uuid,
    given: &str,
    input: &NewAssignment,
    idempotency: Option<&Idempotency>,
) -> Outcome {
    let scope = call.scope();
    let pool = call.state.tokens.pool();
    if let Some(idempotency) = idempotency
        && let Some(earlier) = idempotency
            .earlier(pool, scope, call.request_id)
            .await
            .doing("read an idempotency key")?
    {
        return Err(Refusal::Earlier(earlier));
    }
    let mut tx = pool.begin().await.doing("begin a transaction")?;
    if let Some(idempotency) = idempotency
        && let Some(earlier) = idempotency
            .claim(&mut tx, scope, call.request_id)
            .await
            .doing("claim an idempotency key")?
    {
        return Err(Refusal::Earlier(earlier));
    }
    let locked = sip_admin_accounts::lock(&mut *tx, scope, account_id)
        .await
        .doing("lock a SIP account")?
        .ok_or_else(not_found)?;
    if !matches(given, &account_etag(account_id, locked.revision)) {
        return Err(stale());
    }
    let position = match input.position {
        Some(position) => position,
        None => {
            let next = sip_admin_assignments::next_position(&mut *tx, scope, input.target)
                .await
                .doing("find the next position")?;
            i32::try_from(next).unwrap_or(i32::MAX)
        }
    };
    let id =
        match sip_admin_assignments::insert(&mut *tx, scope, account_id, input.target, position)
            .await
        {
            Ok(id) => id,
            Err(StoreError::Conflict { .. }) => {
                return Err(Refusal::Problem(Problem::coded_conflict(
                    "assignment_exists",
                    "The account is already assigned to this user or group",
                )));
            }
            Err(StoreError::Reference { .. }) => {
                return Err(Refusal::Problem(Problem::validation(vec![
                    FieldError::new("assignee", FieldErrorCode::Invalid),
                ])));
            }
            Err(error) => return Err(Refusal::Store("create an assignment", error)),
        };
    sip_admin_accounts::bump(&mut *tx, scope, account_id)
        .await
        .doing("change a SIP account version")?;
    let view = sip_admin_assignments::view(&mut *tx, scope, id)
        .await
        .doing("read the new assignment")?;
    let account = account_name(&mut tx, call, account_id).await?;
    let assignee = assignee_id(input.target);
    let event = call.event(
        "assignment.created",
        target(id),
        Vec::new(),
        params([("account", &account), ("assignee", &assignee)]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a new assignment")?;
    let body = assignment_view(&view);
    let value = serde_json::to_value(&body).map_err(|_| Refusal::Problem(Problem::internal()))?;
    if let Some(idempotency) = idempotency {
        idempotency
            .record(&mut *tx, scope, StatusCode::CREATED, &value)
            .await
            .doing("record an idempotent response")?;
    }
    tx.commit().await.doing("commit a new assignment")?;
    Ok(json_response(
        StatusCode::CREATED,
        &value,
        Some(&body.etag),
        call.request_id,
    ))
}

enum Edit {
    Move(i32),
    Remove,
}

pub async fn update(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let call = Call::new(state, request_id, context, &parts);
    let Some(id) = path_id(path) else {
        return call.refuse(Problem::not_found());
    };
    let given = match Precondition::require(&parts.headers) {
        Ok(given) => given,
        Err(problem) => return call.refuse(problem),
    };
    let body = match read_json(&call.state.services.readers, &parts.headers, body).await {
        Ok(body) => body,
        Err(problem) => return call.refuse(problem),
    };
    let position = match parse_position(body.fields) {
        Ok(position) => position,
        Err(problem) => return call.refuse(problem),
    };
    call.finish(edit(&call, id, &given, Edit::Move(position)).await)
}

pub async fn remove(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    path: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let call = Call::new(state, request_id, context, &parts);
    let Some(id) = path_id(path) else {
        return call.refuse(Problem::not_found());
    };
    let given = match Precondition::require(&parts.headers) {
        Ok(given) => given,
        Err(problem) => return call.refuse(problem),
    };
    call.finish(edit(&call, id, &given, Edit::Remove).await)
}

async fn edit(call: &Call, id: Uuid, given: &str, edit: Edit) -> Outcome {
    let scope = call.scope();
    let mut tx = call
        .state
        .tokens
        .pool()
        .begin()
        .await
        .doing("begin a transaction")?;
    let account_id = sip_admin_assignments::account_of(&mut *tx, scope, id)
        .await
        .doing("find an assignment")?
        .ok_or_else(not_found)?;
    sip_admin_accounts::lock(&mut *tx, scope, account_id)
        .await
        .doing("lock a SIP account")?
        .ok_or_else(not_found)?;
    let locked = sip_admin_assignments::lock(&mut *tx, scope, id, account_id)
        .await
        .doing("lock an assignment")?
        .ok_or_else(not_found)?;
    if !matches(given, &etag(ASSIGNMENT_KIND, id, locked.revision)) {
        return Err(stale());
    }
    let account = account_name(&mut tx, call, account_id).await?;
    let response = match edit {
        Edit::Move(position) => {
            sip_admin_assignments::set_position(&mut *tx, scope, id, position)
                .await
                .doing("move an assignment")?;
            let view = sip_admin_assignments::view(&mut *tx, scope, id)
                .await
                .doing("read a changed assignment")?;
            let rows = if locked.position == position {
                Vec::new()
            } else {
                vec![json!({"field": "position", "before": locked.position, "after": position})]
            };
            let event = call.event(
                "assignment.updated",
                target(id),
                rows,
                params([("account", &account)]),
            );
            audit::append(&mut *tx, scope, &event)
                .await
                .doing("audit a changed assignment")?;
            let body = assignment_view(&view);
            json_response(StatusCode::OK, &body, Some(&body.etag), call.request_id)
        }
        Edit::Remove => {
            sip_admin_assignments::delete(&mut *tx, scope, id)
                .await
                .doing("delete an assignment")?;
            let event = call.event(
                "assignment.deleted",
                target(id),
                Vec::new(),
                params([("account", &account)]),
            );
            audit::append(&mut *tx, scope, &event)
                .await
                .doing("audit a deleted assignment")?;
            StatusCode::NO_CONTENT.into_response()
        }
    };
    sip_admin_accounts::bump(&mut *tx, scope, account_id)
        .await
        .doing("change a SIP account version")?;
    tx.commit().await.doing("commit an assignment change")?;
    Ok(response)
}
