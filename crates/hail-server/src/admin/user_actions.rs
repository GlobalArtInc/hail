use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::admin::{PasswordSpec, ResetPasswordRequest, ResetPasswordResponse};
use serde_json::json;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{
    actor, failure_key, hash_failed, respond, set_password_policy, signin_of, store_failed,
};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use super::users::representation;
use super::validate;
use crate::passwords::{self, PasswordError, PolicyCheck, Reset};
use crate::store::audit::AuditActor;
use crate::store::users::UserStatus;
use crate::store::{StoreError, admin_users, signin_failures};

pub async fn disable(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(disable_user(&state, request_id, &context, &id, request).await)
}

async fn disable_user(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, _) = request.into_parts();
    let actor = actor(state, context, &parts);
    if id == context.user_id {
        return Err(reject(
            Problem::coded_conflict(
                "cannot_disable_self",
                "An administrator cannot disable their own account",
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
    let admins = admin_users::lock_admins(&mut tx, scope)
        .await
        .map_err(failed)?;
    let target_is_active_admin = admins
        .iter()
        .any(|(admin, status)| *admin == id && *status == UserStatus::Active);
    let others = admins
        .iter()
        .filter(|(admin, status)| *admin != id && *status == UserStatus::Active)
        .count();
    if target_is_active_admin && others == 0 {
        return Err(reject(
            Problem::coded_conflict("last_admin", "This is the last active administrator"),
            request_id,
        ));
    }
    let actor_active = admins
        .iter()
        .any(|(admin, status)| *admin == context.user_id && *status == UserStatus::Active);
    if !actor_active {
        return Err(reject(Problem::forbidden(), request_id));
    }
    let Some(target) = admin_users::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    if target.status == UserStatus::Active {
        admin_users::set_status(&mut tx, scope, id, UserStatus::Disabled)
            .await
            .map_err(failed)?;
    }
    let signed_out = admin_users::sign_out_everywhere(&mut tx, scope, id, context.user_id)
        .await
        .map_err(failed)?;
    if target.status == UserStatus::Active {
        audit_log::record(
            &mut tx,
            scope,
            &actor,
            Change::new(audit_log::USER_DISABLED, audit_log::user_target(id))
                .param(
                    "user",
                    target.display_name.clone().unwrap_or(target.email.clone()),
                )
                .field("status", json!("active"), json!("disabled"))
                .extra("revoked_devices", json!(signed_out.devices))
                .extra("revoked_sessions", json!(signed_out.sessions)),
        )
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

pub async fn enable(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(enable_user(&state, request_id, &context, &id, request).await)
}

async fn enable_user(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, _) = request.into_parts();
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
    let Some(target) = admin_users::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    if target.status == UserStatus::Disabled {
        admin_users::set_status(&mut tx, scope, id, UserStatus::Active)
            .await
            .map_err(failed)?;
        audit_log::record(
            &mut tx,
            scope,
            &actor,
            Change::new(audit_log::USER_ENABLED, audit_log::user_target(id))
                .param(
                    "user",
                    target.display_name.clone().unwrap_or(target.email.clone()),
                )
                .field("status", json!("disabled"), json!("active")),
        )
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

pub async fn unlock(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(unlock_user(&state, request_id, &context, &id, request).await)
}

async fn unlock_user(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, _) = request.into_parts();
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
    let Some(target) = admin_users::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    let name = key.name(scope, &passwords::normalize_username(&target.email));
    let cleared = signin_failures::clear(&mut *tx, scope, &name)
        .await
        .map_err(failed)?;
    if cleared {
        audit_log::record(
            &mut tx,
            scope,
            &actor,
            Change::new(audit_log::USER_UNLOCKED, audit_log::user_target(id)).param(
                "user",
                target.display_name.clone().unwrap_or(target.email.clone()),
            ),
        )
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

pub async fn reset_password(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(reset_user_password(&state, request_id, &context, &id, request).await)
}

async fn reset_user_password(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, body) = request.into_parts();
    let signin = signin_of(state, request_id)?;
    let body =
        request::read_json::<ResetPasswordRequest>(state, request_id, &parts.headers, body).await?;
    let actor = actor(state, context, &parts);
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let key = failure_key(signin, scope, request_id).await?;
    let policy = set_password_policy(state, signin, scope, request_id).await?;
    let input = body.value;
    let (password, generated) = match input.password {
        PasswordSpec::Generate => (
            crate::bootstrap::one_time_password().map_err(|_| {
                tracing::error!(%request_id, "cannot generate a one-time password");
                reject(Problem::internal(), request_id)
            })?,
            true,
        ),
        PasswordSpec::Set { value } => {
            let Some(target) = admin_users::find(state.tokens.pool(), scope, id)
                .await
                .map_err(failed)?
            else {
                return Err(reject(Problem::not_found(), request_id));
            };
            validate::new_password(&policy, &value, &target.email)
                .map_err(|error| reject(Problem::validation(vec![error]), request_id))?;
            (value, false)
        }
    };
    let context_details = actor.context();
    let reset = passwords::reset_password(
        state.tokens.pool(),
        scope,
        signin.hasher(),
        &key,
        Reset {
            user_id: id,
            password: &password,
            must_change: input.must_change,
            policy: if generated {
                PolicyCheck::Skip
            } else {
                PolicyCheck::Enforce(&policy)
            },
            actor: AuditActor::User(context.user_id),
            end_sessions: input.sign_out_devices,
            context: Some(&context_details),
        },
    )
    .await;
    match reset {
        Ok(_) => {}
        Err(PasswordError::UnknownUser) => return Err(reject(Problem::not_found(), request_id)),
        Err(PasswordError::Store(error)) => return Err(failed(error)),
        Err(PasswordError::Hash(error)) => return Err(hash_failed(&error, request_id)),
        Err(PasswordError::Policy(_) | PasswordError::Empty) => {
            return Err(reject(
                Problem::invalid_field(
                    "password.value",
                    hail_proto::problem::FieldErrorCode::Invalid,
                ),
                request_id,
            ));
        }
    }
    let mut connection = state
        .tokens
        .pool()
        .acquire()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some((_, user)) = representation(state, &mut connection, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    let etag = user.etag.clone();
    let response = ResetPasswordResponse {
        user,
        one_time_password: generated.then_some(password),
    };
    Ok(request::json(
        StatusCode::OK,
        &response,
        Some(&etag),
        request_id,
    ))
}
