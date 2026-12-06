use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::Response;
use hail_proto::admin::DevicePage;
use serde_json::json;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{actor, respond, store_failed};
use super::cursor::{self, CursorKind};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, DEFAULT_LIMIT, Query, Rejection, reject};
use super::views;
use crate::store::StoreError;
use crate::store::admin_devices::{self, DeviceFilter, Revocation, SeenCursor};
use crate::store::devices::DeviceStatus;

pub async fn list(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    uri: Uri,
) -> Response {
    respond(list_devices(&state, request_id, &context, &uri).await)
}

async fn list_devices(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    uri: &Uri,
) -> Result<Response, Rejection> {
    let query = Query::parse(
        uri.query(),
        &["q", "status", "platform", "user_id", "cursor", "limit"],
        request_id,
    )?;
    let filter = DeviceFilter {
        q: query.text("q", request_id)?,
        status: query.one_of(
            "status",
            &[
                ("active", DeviceStatus::Active),
                ("revoked", DeviceStatus::Revoked),
            ],
            request_id,
        )?,
        platform: query.text("platform", request_id)?,
        user_id: query.uuid("user_id", request_id)?,
    };
    let limit = query.limit(DEFAULT_LIMIT, request_id)?;
    let after = cursor::read_time_cursor(&query, CursorKind::Devices, request_id)?.map(|cursor| {
        SeenCursor {
            last_seen: cursor.at,
            id: cursor.id,
        }
    });
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let pool = state.tokens.pool();
    let mut rows = admin_devices::list(pool, scope, &filter, after, i64::from(limit) + 1)
        .await
        .map_err(failed)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let total = admin_devices::count(pool, scope, &filter)
        .await
        .map_err(failed)?;
    let next_cursor = rows
        .last()
        .filter(|_| more)
        .and_then(|last| cursor::time_cursor(CursorKind::Devices, last.last_seen, last.id));
    let page = DevicePage {
        items: rows.iter().map(views::device).collect(),
        next_cursor,
        total: u64::try_from(total).ok(),
    };
    Ok(request::json(StatusCode::OK, &page, None, request_id))
}

pub async fn revoke(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(revoke_device(&state, request_id, &context, &id, request).await)
}

async fn revoke_device(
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
    let revocation = admin_devices::revoke(&mut tx, scope, id, context.user_id)
        .await
        .map_err(failed)?;
    let Some(device) = admin_devices::find(&mut *tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    match revocation {
        Revocation::Missing => return Err(reject(Problem::not_found(), request_id)),
        Revocation::AlreadyRevoked => {}
        Revocation::Revoked { sessions } => {
            let user = views::person(&device.user);
            audit_log::record(
                &mut tx,
                scope,
                &actor,
                Change::new(audit_log::DEVICE_REVOKED, audit_log::device_target(id))
                    .param("device", device.model.clone().unwrap_or_default())
                    .param("user", user.display_name)
                    .field("status", json!("active"), json!("revoked"))
                    .extra("revoked_sessions", json!(sessions)),
            )
            .await
            .map_err(failed)?;
        }
    }
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let view = views::device(&device);
    let etag = view.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &view,
        Some(&etag),
        request_id,
    ))
}
