use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use hail_proto::admin::MemberPage;
use uuid::Uuid;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{actor, respond, store_failed};
use super::cursor::{self, CursorKind};
use super::groups::local;
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, DEFAULT_LIMIT, Query, Rejection, reject};
use super::views;
use crate::store::{StoreError, admin_groups};

pub async fn list(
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
    let next_cursor = rows
        .last()
        .filter(|_| more)
        .and_then(|last| cursor::name_cursor(CursorKind::Members, &last.sort_key, last.person.id));
    let page = MemberPage {
        items: rows
            .iter()
            .map(|member| views::person(&member.person))
            .collect(),
        next_cursor,
        total: u64::try_from(total).ok(),
    };
    Ok(request::json(StatusCode::OK, &page, None, request_id))
}

pub async fn add(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path((id, user_id)): Path<(String, String)>,
    request: Request,
) -> Response {
    respond(change_member(&state, request_id, &context, (&id, &user_id), request, true).await)
}

pub async fn remove(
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
