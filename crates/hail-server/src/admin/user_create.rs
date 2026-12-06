use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::Secret;
use hail_proto::admin::{CreateUserRequest, CreateUserResponse, PasswordSpec};
use hail_proto::problem::FieldErrorCode;
use serde_json::{Value, json};
use uuid::Uuid;

use super::AdminState;
use super::audit_log::{self, Change};
use super::common::{
    actor, failure_key, hash_failed, respond, set_password_policy, signin_of, store_failed,
};
use super::groups::local;
use super::guard::AdminContext;
use super::idempotency::Idempotency;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use super::users::{EMAIL_KEY, representation};
use super::validate::{self, Errors};
use super::wire;
use crate::passwords::{self, PasswordPolicy};
use crate::store::users::{self, NewUser};
use crate::store::{StoreError, admin_groups, user_passwords};

pub async fn create(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    request: Request,
) -> Response {
    respond(create_user(&state, request_id, &context, request).await)
}

struct NewAccount {
    email: String,
    display_name: String,
    attributes: Value,
    groups: Vec<(usize, Uuid)>,
    password: Option<Secret>,
}

fn new_account(
    policy: &PasswordPolicy,
    input: CreateUserRequest,
    request_id: RequestId,
) -> Result<NewAccount, Rejection> {
    let mut errors = Errors::new();
    let email = errors.take(validate::email(&input.email));
    let display_name = errors.take(validate::display_name(&input.display_name));
    let extension = errors.take(validate::extension(&input.attributes.unwrap_or_default()));
    let groups = errors.take(validate::group_ids(&input.group_ids));
    let password = match input.password {
        PasswordSpec::Generate => None,
        PasswordSpec::Set { value } => {
            if let Some(email) = &email {
                errors.take(validate::new_password(policy, &value, email));
            }
            Some(value)
        }
    };
    errors
        .finish()
        .map_err(|errors| reject(Problem::validation(errors), request_id))?;
    match (email, display_name, extension, groups) {
        (Some(email), Some(display_name), Some(extension), Some(groups)) => Ok(NewAccount {
            email,
            display_name,
            attributes: validate::with_extension(&json!({}), extension.as_deref()),
            groups,
            password,
        }),
        _ => Err(reject(Problem::internal(), request_id)),
    }
}

async fn create_user(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    request: Request,
) -> Result<Response, Rejection> {
    let (parts, body) = request.into_parts();
    let signin = signin_of(state, request_id)?;
    let key =
        wire::idempotency_key(&parts.headers).map_err(|problem| reject(problem, request_id))?;
    let body =
        request::read_json::<CreateUserRequest>(state, request_id, &parts.headers, body).await?;
    let actor = actor(state, context, &parts);
    let scope = &context.scope;
    let policy = set_password_policy(state, signin, scope, request_id).await?;
    let account = new_account(&policy, body.value, request_id)?;
    let failure = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let idempotency =
        key.map(|key| Idempotency::new(context, key, &parts.method, parts.uri.path(), &body.raw));
    wire::wipe(body.raw);
    if let Some(idempotency) = &idempotency
        && let Some(earlier) = idempotency
            .earlier(state.tokens.pool(), scope, request_id)
            .await
            .map_err(failed)?
    {
        return Ok(earlier.respond(request_id));
    }
    let generated = account.password.is_none();
    let password = match account.password {
        Some(password) => password,
        None => crate::bootstrap::one_time_password().map_err(|_| {
            tracing::error!(%request_id, "cannot generate a one-time password");
            reject(Problem::internal(), request_id)
        })?,
    };
    let hash = signin
        .hasher()
        .ticket()
        .map_err(|error| hash_failed(&error, request_id))?
        .hash(passwords::plaintext(&password))
        .await
        .map_err(|error| hash_failed(&error, request_id))?;
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    if let Some(idempotency) = &idempotency
        && let Some(earlier) = idempotency
            .claim(&mut tx, scope, request_id)
            .await
            .map_err(failed)?
    {
        tx.rollback().await.map_err(|error| failed(error.into()))?;
        return Ok(earlier.respond(request_id));
    }
    let mut locking = account.groups.clone();
    locking.sort_by_key(|(_, group)| *group);
    let mut unknown = None;
    for (index, group) in locking {
        match admin_groups::lock(&mut tx, scope, group)
            .await
            .map_err(failed)?
        {
            Some(locked) => local(&locked, request_id)?,
            None => unknown = Some(unknown.map_or(index, |seen: usize| seen.min(index))),
        }
    }
    if let Some(index) = unknown {
        return Err(reject(
            Problem::invalid_field(format!("group_ids.{index}"), FieldErrorCode::UnknownField),
            request_id,
        ));
    }
    let created = users::create(
        &mut *tx,
        scope,
        &NewUser {
            email: account.email.clone(),
            display_name: Some(account.display_name.clone()),
            attributes: account.attributes,
            must_change_password: true,
            dev_seeded: false,
        },
    )
    .await;
    let created = match created {
        Ok(user) => user,
        Err(StoreError::Conflict { constraint }) if constraint == EMAIL_KEY => {
            return Err(reject(
                Problem::taken("email_taken", "email", "The e-mail address is already used"),
                request_id,
            ));
        }
        Err(error) => return Err(failed(error)),
    };
    user_passwords::upsert(&mut *tx, scope, created.id, &hash, true)
        .await
        .map_err(failed)?;
    for (index, group) in &account.groups {
        match admin_groups::add_member(&mut tx, scope, *group, created.id).await {
            Ok(_) => {}
            Err(StoreError::Reference { .. }) => {
                return Err(reject(
                    Problem::invalid_field(
                        format!("group_ids.{index}"),
                        FieldErrorCode::UnknownField,
                    ),
                    request_id,
                ));
            }
            Err(error) => return Err(failed(error)),
        }
    }
    audit_log::record(
        &mut tx,
        scope,
        &actor,
        Change::new(audit_log::USER_CREATED, audit_log::user_target(created.id))
            .param("user", account.display_name.clone())
            .extra("generated_password", json!(generated))
            .extra(
                "groups",
                json!(
                    account
                        .groups
                        .iter()
                        .map(|(_, group)| group.to_string())
                        .collect::<Vec<_>>()
                ),
            ),
    )
    .await
    .map_err(failed)?;
    let Some((_, user)) = representation(state, &mut tx, signin, &failure, scope, created.id)
        .await
        .map_err(failed)?
    else {
        return Err(failed(StoreError::NotFound));
    };
    let stored = CreateUserResponse {
        user: user.clone(),
        one_time_password: None,
        password_unavailable: generated,
    };
    let stored = serde_json::to_value(&stored).map_err(|error| {
        tracing::error!(%error, %request_id, "cannot encode a created user");
        reject(Problem::internal(), request_id)
    })?;
    if let Some(idempotency) = &idempotency {
        idempotency
            .record(&mut *tx, scope, StatusCode::CREATED, &stored)
            .await
            .map_err(failed)?;
    }
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = user.etag.clone();
    let response = CreateUserResponse {
        user,
        one_time_password: generated.then_some(password),
        password_unavailable: false,
    };
    Ok(request::json(
        StatusCode::CREATED,
        &response,
        Some(&etag),
        request_id,
    ))
}
