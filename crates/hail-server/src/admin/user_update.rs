use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::admin::UpdateUserRequest;
use serde_json::json;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{actor, failure_key, respond, signin_of, store_failed};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use super::users::{EMAIL_KEY, representation};
use super::validate::{self, Errors};
use super::views;
use super::wire;
use crate::store::users::{self, UserChanges};
use crate::store::{StoreError, admin_users};

pub async fn update(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(update_user(&state, request_id, &context, &id, request).await)
}

struct Edit {
    email: Option<String>,
    display_name: Option<String>,
    extension: Option<Option<String>>,
    must_change_password: Option<bool>,
}

fn edit(input: UpdateUserRequest, request_id: RequestId) -> Result<Edit, Rejection> {
    let mut errors = Errors::new();
    let email = input
        .email
        .and_then(|value| errors.take(validate::email(&value)));
    let display_name = input
        .display_name
        .and_then(|value| errors.take(validate::display_name(&value)));
    let extension = input
        .attributes
        .and_then(|value| errors.take(validate::extension(&value)));
    errors
        .finish()
        .map_err(|errors| reject(Problem::validation(errors), request_id))?;
    Ok(Edit {
        email,
        display_name,
        extension,
        must_change_password: input.must_change_password,
    })
}

async fn update_user(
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
        request::read_json::<UpdateUserRequest>(state, request_id, &parts.headers, body).await?;
    let actor = actor(state, context, &parts);
    let edit = edit(body.value, request_id)?;
    let scope = &context.scope;
    let key = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let password = admin_users::lock_password(&mut tx, scope, id)
        .await
        .map_err(failed)?;
    let Some(current) = admin_users::lock(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    wire::if_match(&parts.headers, &wire::etag("user", id, current.version))
        .map_err(|problem| reject(problem, request_id))?;
    let before_extension = views::attributes(&current.attributes).extension;
    let after_extension = match &edit.extension {
        Some(extension) => extension.clone(),
        None => before_extension.clone(),
    };
    let changes = UserChanges {
        email: edit.email.clone().unwrap_or_else(|| current.email.clone()),
        display_name: edit
            .display_name
            .clone()
            .or_else(|| current.display_name.clone()),
        attributes: validate::with_extension(&current.attributes, after_extension.as_deref()),
        must_change_password: edit
            .must_change_password
            .unwrap_or(current.must_change_password),
    };
    match users::update(&mut *tx, scope, id, &changes).await {
        Ok(_) => {}
        Err(StoreError::Conflict { constraint }) if constraint == EMAIL_KEY => {
            return Err(reject(
                Problem::taken("email_taken", "email", "The e-mail address is already used"),
                request_id,
            ));
        }
        Err(error) => return Err(failed(error)),
    }
    if let (Some(must_change), Some(_)) = (edit.must_change_password, password) {
        admin_users::set_password_must_change(&mut tx, scope, id, must_change)
            .await
            .map_err(failed)?;
    }
    let change = Change::new(audit_log::USER_UPDATED, audit_log::user_target(id))
        .param(
            "user",
            changes
                .display_name
                .clone()
                .unwrap_or_else(|| changes.email.clone()),
        )
        .field(
            "display_name",
            json!(current.display_name),
            json!(changes.display_name),
        )
        .field("email", json!(current.email), json!(changes.email))
        .field("extension", json!(before_extension), json!(after_extension))
        .field(
            "must_change_password",
            json!(current.must_change_password),
            json!(changes.must_change_password),
        );
    if !change.diff.is_empty() {
        audit_log::record(&mut tx, scope, &actor, change)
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
