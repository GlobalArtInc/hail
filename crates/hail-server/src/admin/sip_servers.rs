use axum::extract::rejection::PathRejection;
use axum::extract::{Path, RawQuery, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use hail_proto::admin::{AdminSipServer, SipServerFields, SipServerPage};
use hail_proto::problem::{FieldError, FieldErrorCode};
use serde_json::Value;
use uuid::Uuid;

use super::AdminState;
use super::call::{Call, Doing, Outcome, Refusal, diff, params};
use super::guard::AdminContext;
use super::idempotency::Idempotency;
use super::page::{self, Cursor, Filters};
use super::problem::{Problem, RequestId};
use super::sip_server_fields::{
    KIND, audit_view, count, detail, fields_of, parse_fields, server_etag, summary, to_profile,
};
use super::wire::{Precondition, idempotency_key, json_response, matches, path_id, read_json};
use crate::store::StoreError;
use crate::store::audit;
use crate::store::sip_admin_servers;

fn target(id: Uuid) -> String {
    format!("{KIND}:{id}")
}

fn encoded(body: &AdminSipServer) -> Result<Value, Refusal> {
    serde_json::to_value(body).map_err(|_| Refusal::Problem(Problem::internal()))
}

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    RawQuery(query): RawQuery,
) -> Response {
    let query = match page::parse(query.as_deref(), Filters::None) {
        Ok(query) => query,
        Err(problem) => return problem.respond(request_id),
    };
    let pool = state.tokens.pool();
    let scope = &context.scope;
    let after = query
        .after
        .as_ref()
        .map(|cursor| (cursor.key.as_str(), cursor.id));
    let listed = async {
        let rows = sip_admin_servers::page(pool, scope, after, query.limit + 1).await?;
        let total = sip_admin_servers::count(pool, scope).await?;
        Ok::<_, StoreError>((rows, total))
    };
    let (mut rows, total) = match listed.await {
        Ok(listed) => listed,
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot list SIP servers");
            return Problem::store(&error).respond(request_id);
        }
    };
    let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
    let next_cursor = if rows.len() > limit {
        rows.truncate(limit);
        rows.last().map(|row| {
            Cursor {
                key: row.sort_key.clone(),
                id: row.row.id,
            }
            .encode()
        })
    } else {
        None
    };
    let body = SipServerPage {
        items: rows.iter().map(summary).collect(),
        next_cursor,
        total: Some(count(total)),
    };
    json_response(StatusCode::OK, &body, None, request_id)
}

pub async fn show(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let Some(id) = path_id(path) else {
        return Problem::not_found().respond(request_id);
    };
    let found = sip_admin_servers::find(state.tokens.pool(), &context.scope, id).await;
    match found.and_then(|row| row.as_ref().map(detail).transpose()) {
        Ok(Some(body)) => json_response(StatusCode::OK, &body, Some(&body.etag), request_id),
        Ok(None) => Problem::not_found().respond(request_id),
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot read a SIP server");
            Problem::store(&error).respond(request_id)
        }
    }
}

pub async fn create(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let call = Call::new(state, request_id, context, &parts);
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
    let fields = match parse_fields(body.fields) {
        Ok(fields) => fields,
        Err(problem) => return call.refuse(problem),
    };
    call.finish(create_in(&call, &fields, idempotency.as_ref()).await)
}

async fn create_in(
    call: &Call,
    fields: &SipServerFields,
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
    let id =
        sip_admin_servers::insert(&mut *tx, scope, &to_profile(fields), fields.credential_mode)
            .await
            .doing("create a SIP server")?;
    let row = sip_admin_servers::find(&mut *tx, scope, id)
        .await
        .doing("read the new SIP server")?
        .ok_or(Refusal::Problem(Problem::internal()))?;
    let body = detail(&row).doing("read the new SIP server")?;
    let event = call.event(
        "sip_server.created",
        target(id),
        Vec::new(),
        params([("server", &fields.label)]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a new SIP server")?;
    let value = encoded(&body)?;
    if let Some(idempotency) = idempotency {
        idempotency
            .record(&mut *tx, scope, StatusCode::CREATED, &value)
            .await
            .doing("record an idempotent response")?;
    }
    tx.commit().await.doing("commit a new SIP server")?;
    Ok(json_response(
        StatusCode::CREATED,
        &value,
        Some(&body.etag),
        call.request_id,
    ))
}

pub async fn replace(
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
    let fields = match parse_fields(body.fields) {
        Ok(fields) => fields,
        Err(problem) => return call.refuse(problem),
    };
    call.finish(replace_in(&call, id, &given, &fields).await)
}

async fn replace_in(call: &Call, id: Uuid, given: &str, fields: &SipServerFields) -> Outcome {
    let scope = call.scope();
    let mut tx = call
        .state
        .tokens
        .pool()
        .begin()
        .await
        .doing("begin a transaction")?;
    let locked = sip_admin_servers::lock(&mut *tx, scope, id, true)
        .await
        .doing("lock a SIP server")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    if !matches(given, &server_etag(id, locked.revision)) {
        return Err(Refusal::Problem(Problem::precondition_failed()));
    }
    let before = sip_admin_servers::find(&mut *tx, scope, id)
        .await
        .doing("read a SIP server")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    let before = fields_of(&before).doing("read a SIP server")?;
    sip_admin_servers::replace(
        &mut *tx,
        scope,
        id,
        &to_profile(fields),
        fields.credential_mode,
    )
    .await
    .doing("change a SIP server")?;
    if locked.domain != fields.domain {
        match sip_admin_servers::readdress_accounts(&mut *tx, scope, id, &fields.domain).await {
            Ok(_) => {}
            Err(StoreError::Conflict { .. }) => {
                return Err(Refusal::Problem(Problem::conflict(vec![FieldError::new(
                    "domain",
                    FieldErrorCode::Taken,
                )])));
            }
            Err(error) => return Err(Refusal::Store("readdress accounts", error)),
        }
    }
    let row = sip_admin_servers::find(&mut *tx, scope, id)
        .await
        .doing("read a changed SIP server")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    let body = detail(&row).doing("read a changed SIP server")?;
    let event = call.event(
        "sip_server.updated",
        target(id),
        diff(&audit_view(&before), &audit_view(fields)),
        params([("server", &fields.label)]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a changed SIP server")?;
    tx.commit().await.doing("commit a changed SIP server")?;
    Ok(json_response(
        StatusCode::OK,
        &body,
        Some(&body.etag),
        call.request_id,
    ))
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
    call.finish(remove_in(&call, id, &given).await)
}

fn in_use() -> Refusal {
    Refusal::Problem(Problem::coded_conflict(
        "sip_server_in_use",
        "The SIP server still has accounts",
    ))
}

async fn remove_in(call: &Call, id: Uuid, given: &str) -> Outcome {
    let scope = call.scope();
    let mut tx = call
        .state
        .tokens
        .pool()
        .begin()
        .await
        .doing("begin a transaction")?;
    let locked = sip_admin_servers::lock(&mut *tx, scope, id, true)
        .await
        .doing("lock a SIP server")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    if !matches(given, &server_etag(id, locked.revision)) {
        return Err(Refusal::Problem(Problem::precondition_failed()));
    }
    let row = sip_admin_servers::find(&mut *tx, scope, id)
        .await
        .doing("read a SIP server")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    if row.account_count > 0 {
        return Err(in_use());
    }
    match sip_admin_servers::delete(&mut *tx, scope, id).await {
        Ok(()) => {}
        Err(StoreError::Reference { .. }) => return Err(in_use()),
        Err(error) => return Err(Refusal::Store("delete a SIP server", error)),
    }
    let event = call.event(
        "sip_server.deleted",
        target(id),
        Vec::new(),
        params([("server", row.row.server.label())]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a deleted SIP server")?;
    tx.commit().await.doing("commit a deleted SIP server")?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
