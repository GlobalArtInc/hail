use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use hail_proto::admin::{
    AccountRef, CreateGroupRequest, Group, GroupPage, MemberPage, UpdateGroupRequest,
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{actor, failure_key, respond, signin_of, store_failed};
use super::cursor::{self, CursorKind};
use super::guard::AdminContext;
use super::idempotency::{Outcome, Replay};
use super::problem::{Problem, RequestId};
use super::request::{self, DEFAULT_LIMIT, Query, Rejection, reject};
use super::validate;
use super::views;
use crate::store::admin_groups::{self, LockedGroup};
use crate::store::groups::{self, GroupSource};
use crate::store::{OrgScope, StoreError};

const ROUTE_CREATE: &str = "POST /groups";
const NAME_KEY: &str = "app_group_org_name_key";

fn name_taken(request_id: RequestId) -> Rejection {
    reject(
        Problem::taken("group_name_taken", "name", "The group name is already used"),
        request_id,
    )
}

async fn detail(
    connection: &mut PgConnection,
    scope: &OrgScope,
    id: Uuid,
) -> Result<Option<Group>, StoreError> {
    let Some(summary) = admin_groups::find(&mut *connection, scope, id).await? else {
        return Ok(None);
    };
    let lines = admin_groups::lines(&mut *connection, scope, id).await?;
    Ok(Some(Group {
        summary: views::group_summary(&summary),
        lines: lines
            .into_iter()
            .map(|line| AccountRef {
                id: line.id.to_string(),
                label: line.label.unwrap_or_else(|| line.aor.clone()),
                aor: line.aor,
            })
            .collect(),
    }))
}

fn local(group: &LockedGroup, request_id: RequestId) -> Result<(), Rejection> {
    if group.source == GroupSource::Local {
        Ok(())
    } else {
        Err(reject(
            Problem::conflict("conflict", "Groups from other sources are read-only"),
            request_id,
        ))
    }
}

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    uri: Uri,
) -> Response {
    respond(list_groups(&state, request_id, &context, &uri).await)
}

async fn list_groups(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    uri: &Uri,
) -> Result<Response, Rejection> {
    let query = Query::parse(uri.query(), &["q", "cursor", "limit"], request_id)?;
    let q = query.text("q", request_id)?;
    let limit = query.limit(DEFAULT_LIMIT, request_id)?;
    let after = cursor::read_name_cursor(&query, CursorKind::Groups, request_id)?;
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let pool = state.tokens.pool();
    let mut rows = admin_groups::list(
        pool,
        scope,
        q.as_deref(),
        after.as_ref(),
        i64::from(limit) + 1,
    )
    .await
    .map_err(failed)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let total = admin_groups::count(pool, scope, q.as_deref())
        .await
        .map_err(failed)?;
    let next_cursor = rows.last().filter(|_| more).and_then(|last| {
        cursor::name_cursor(CursorKind::Groups, &last.name.to_lowercase(), last.id)
    });
    let page = GroupPage {
        items: rows.iter().map(views::group_summary).collect(),
        next_cursor,
        total: u64::try_from(total).ok(),
    };
    Ok(request::json(StatusCode::OK, &page, None, request_id))
}

pub async fn show(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
) -> Response {
    respond(show_group(&state, request_id, &context, &id).await)
}

async fn show_group(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut connection = state
        .tokens
        .pool()
        .acquire()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some(group) = detail(&mut connection, &context.scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    let etag = group.summary.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &group,
        Some(&etag),
        request_id,
    ))
}

pub async fn create(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    request: Request,
) -> Response {
    respond(create_group(&state, request_id, &context, request).await)
}

async fn create_group(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    request: Request,
) -> Result<Response, Rejection> {
    let (parts, body) = request.into_parts();
    let signin = signin_of(state, request_id)?;
    let key = request::idempotency_key(&parts.headers, request_id)?;
    let body =
        request::read_json::<CreateGroupRequest>(state, request_id, &parts.headers, body).await?;
    let actor = actor(state, context, &parts);
    let name = validate::group_name(&body.value.name)
        .map_err(|error| reject(Problem::invalid(vec![error]), request_id))?;
    let scope = &context.scope;
    let failure = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let replay = Replay::new(
        context,
        &failure,
        ROUTE_CREATE,
        key,
        &body.raw,
        state.tokens.now(),
        request_id,
    );
    if let Outcome::Answer(response) = replay.check(state.tokens.pool()).await.map_err(failed)? {
        return Ok(*response);
    }
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    if !replay.claim(&mut tx).await.map_err(failed)? {
        tx.rollback().await.map_err(|error| failed(error.into()))?;
        return match replay.check(state.tokens.pool()).await.map_err(failed)? {
            Outcome::Answer(response) => Ok(*response),
            Outcome::Fresh => Err(reject(Problem::unavailable(), request_id)),
        };
    }
    let created = match groups::create(&mut *tx, scope, &name, GroupSource::Local).await {
        Ok(group) => group,
        Err(StoreError::Conflict { constraint }) if constraint == NAME_KEY => {
            return Err(name_taken(request_id));
        }
        Err(error) => return Err(failed(error)),
    };
    audit_log::record(
        &mut tx,
        scope,
        &actor,
        Change::new(
            audit_log::GROUP_CREATED,
            audit_log::group_target(created.id),
        )
        .param("group", name.clone()),
    )
    .await
    .map_err(failed)?;
    let Some(group) = detail(&mut tx, scope, created.id).await.map_err(failed)? else {
        return Err(failed(StoreError::NotFound));
    };
    let stored = serde_json::to_value(&group).map_err(|error| {
        tracing::error!(%error, %request_id, "cannot encode a created group");
        reject(Problem::internal(), request_id)
    })?;
    replay
        .complete(&mut tx, StatusCode::CREATED, &stored)
        .await
        .map_err(failed)?;
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = group.summary.etag.clone();
    Ok(request::json(
        StatusCode::CREATED,
        &group,
        Some(&etag),
        request_id,
    ))
}

pub async fn update(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(update_group(&state, request_id, &context, &id, request).await)
}

async fn update_group(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, body) = request.into_parts();
    let body =
        request::read_json::<UpdateGroupRequest>(state, request_id, &parts.headers, body).await?;
    let actor = actor(state, context, &parts);
    let name = validate::group_name(&body.value.name)
        .map_err(|error| reject(Problem::invalid(vec![error]), request_id))?;
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some(current) = admin_groups::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    request::require_match(
        &parts.headers,
        &request::etag("group", id, current.version),
        request_id,
    )?;
    local(&current, request_id)?;
    match groups::rename(&mut *tx, scope, id, &name).await {
        Ok(_) => {}
        Err(StoreError::Conflict { constraint }) if constraint == NAME_KEY => {
            return Err(name_taken(request_id));
        }
        Err(error) => return Err(failed(error)),
    }
    let change = Change::new(audit_log::GROUP_UPDATED, audit_log::group_target(id))
        .param("group", name.clone())
        .field("name", json!(current.name), json!(name));
    if !change.diff.is_empty() {
        audit_log::record(&mut tx, scope, &actor, change)
            .await
            .map_err(failed)?;
    }
    let Some(group) = detail(&mut tx, scope, id).await.map_err(failed)? else {
        return Err(failed(StoreError::NotFound));
    };
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = group.summary.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &group,
        Some(&etag),
        request_id,
    ))
}

pub async fn delete(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(delete_group(&state, request_id, &context, &id, request).await)
}

async fn delete_group(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, _) = request.into_parts();
    let actor = actor(state, context, &parts);
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some(current) = admin_groups::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    request::require_match(
        &parts.headers,
        &request::etag("group", id, current.version),
        request_id,
    )?;
    local(&current, request_id)?;
    groups::delete(&mut *tx, scope, id).await.map_err(failed)?;
    audit_log::record(
        &mut tx,
        scope,
        &actor,
        Change::new(audit_log::GROUP_DELETED, audit_log::group_target(id))
            .param("group", current.name.clone()),
    )
    .await
    .map_err(failed)?;
    tx.commit().await.map_err(|error| failed(error.into()))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn members(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    uri: Uri,
) -> Response {
    respond(list_members(&state, request_id, &context, &id, &uri).await)
}

async fn list_members(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    uri: &Uri,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let query = Query::parse(uri.query(), &["q", "cursor", "limit"], request_id)?;
    let q = query.text("q", request_id)?;
    let limit = query.limit(DEFAULT_LIMIT, request_id)?;
    let after = cursor::read_name_cursor(&query, CursorKind::Members, request_id)?;
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let pool = state.tokens.pool();
    if admin_groups::find(pool, scope, id)
        .await
        .map_err(failed)?
        .is_none()
    {
        return Err(reject(Problem::not_found(), request_id));
    }
    let mut rows = admin_groups::members(
        pool,
        scope,
        id,
        q.as_deref(),
        after.as_ref(),
        i64::from(limit) + 1,
    )
    .await
    .map_err(failed)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let total = admin_groups::count_members(pool, scope, id, q.as_deref())
        .await
        .map_err(failed)?;
    let next_cursor = rows.last().filter(|_| more).and_then(|last| {
        let key = last
            .display_name
            .as_deref()
            .unwrap_or(&last.email)
            .to_lowercase();
        cursor::name_cursor(CursorKind::Members, &key, last.id)
    });
    let page = MemberPage {
        items: rows.iter().map(views::person).collect(),
        next_cursor,
        total: u64::try_from(total).ok(),
    };
    Ok(request::json(StatusCode::OK, &page, None, request_id))
}

pub async fn add_member(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path((id, user_id)): Path<(String, String)>,
    request: Request,
) -> Response {
    respond(change_member(&state, request_id, &context, (&id, &user_id), request, true).await)
}

pub async fn remove_member(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path((id, user_id)): Path<(String, String)>,
    request: Request,
) -> Response {
    respond(
        change_member(
            &state,
            request_id,
            &context,
            (&id, &user_id),
            request,
            false,
        )
        .await,
    )
}

async fn change_member(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    (id, user_id): (&str, &str),
    request: Request,
    add: bool,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let user_id = match Uuid::try_parse(user_id) {
        Ok(user_id) => Some(user_id),
        Err(_) if add => return Err(reject(Problem::not_found(), request_id)),
        Err(_) => None,
    };
    let (parts, _) = request.into_parts();
    let actor = actor(state, context, &parts);
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some(group) = admin_groups::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    local(&group, request_id)?;
    let Some(user_id) = user_id else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let changed = if add {
        if !admin_groups::user_exists(&mut *tx, scope, user_id)
            .await
            .map_err(failed)?
        {
            return Err(reject(Problem::not_found(), request_id));
        }
        admin_groups::add_member(&mut tx, scope, id, user_id)
            .await
            .map_err(failed)?
    } else {
        admin_groups::remove_member(&mut tx, scope, id, user_id)
            .await
            .map_err(failed)?
    };
    if changed {
        let action = if add {
            audit_log::GROUP_MEMBER_ADDED
        } else {
            audit_log::GROUP_MEMBER_REMOVED
        };
        audit_log::record(
            &mut tx,
            scope,
            &actor,
            Change::new(action, audit_log::group_target(id))
                .param("group", group.name.clone())
                .param("user", user_id.to_string()),
        )
        .await
        .map_err(failed)?;
    }
    tx.commit().await.map_err(|error| failed(error.into()))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
