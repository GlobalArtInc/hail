use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};
use uuid::Uuid;

use super::AdminState;
use super::admins::{Admins, last_admin};
use super::audit_log::{self, Change};
use super::common::{actor, failure_key, respond, signin_of, store_failed};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use super::users::representation;
use crate::store::admin_roles::{self, AdminRole};
use crate::store::{StoreError, admin_user_changes, admin_users};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Granted,
    Revoked,
}

fn roles(held: bool) -> Value {
    if held {
        json!([AdminRole::Admin.as_str()])
    } else {
        json!([])
    }
}

pub async fn grant(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(change(&state, request_id, &context, &id, request, Wanted::Granted).await)
}

pub async fn revoke(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(change(&state, request_id, &context, &id, request, Wanted::Revoked).await)
}

async fn change(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
    wanted: Wanted,
) -> Result<Response, Rejection> {
    let id: Uuid = request::parse_id(id, request_id)?;
    let (parts, _) = request.into_parts();
    let actor = actor(state, context, &parts);
    if wanted == Wanted::Revoked && id == context.user_id {
        return Err(reject(
            Problem::coded_conflict(
                "cannot_revoke_self",
                "An administrator cannot remove their own administrator role",
            ),
            request_id,
        ));
    }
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
    let admins = Admins::lock(&mut tx, scope).await.map_err(failed)?;
    let Some(target) = admin_users::lock_no_key_update(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    if wanted == Wanted::Revoked && admins.last_active(id) {
        return Err(reject(last_admin(), request_id));
    }
    if !admins.is_active(context.user_id) {
        return Err(reject(Problem::forbidden(), request_id));
    }
    let held = admin_roles::roles_of(&mut *tx, scope, id)
        .await
        .map_err(failed)?
        .contains(&AdminRole::Admin);
    let grant = wanted == Wanted::Granted;
    if held != grant {
        let name = target.display_name.clone().unwrap_or(target.email.clone());
        let mut record = Change::new(
            if grant {
                audit_log::USER_ROLE_GRANTED
            } else {
                audit_log::USER_ROLE_REVOKED
            },
            audit_log::user_target(id),
        )
        .param("user", name)
        .param("role", AdminRole::Admin.as_str())
        .field("roles", roles(held), roles(grant));
        if grant {
            admin_roles::grant(&mut *tx, scope, id, AdminRole::Admin)
                .await
                .map_err(failed)?;
        } else {
            admin_roles::revoke(&mut *tx, scope, id, AdminRole::Admin)
                .await
                .map_err(failed)?;
            let ended = admin_user_changes::end_console_sessions(&mut tx, scope, id)
                .await
                .map_err(failed)?;
            record = record.extra("ended_console_sessions", json!(ended));
        }
        admin_user_changes::bump_user(&mut tx, scope, id)
            .await
            .map_err(failed)?;
        audit_log::record(&mut tx, scope, &actor, record)
            .await
            .map_err(failed)?;
    }
    let Some((_, user)) = representation(state, &mut tx, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(failed(StoreError::NotFound));
    };
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = user.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &user,
        Some(&etag),
        request_id,
    ))
}
