use std::sync::Arc;

use axum::http::request::Parts;
use axum::response::Response;
use hail_proto::problem::FieldErrorCode;

use super::AdminState;
use super::audit_log::Actor;
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use crate::http::PeerAddr;
use crate::passwords::{HashError, PasswordPolicy, method};
use crate::signin::{FailureKey, SigninService};
use crate::store::auth_methods::{self, DEFAULT_METHOD_ID};
use crate::store::{OrgScope, StoreError};

pub fn respond(result: Result<Response, Rejection>) -> Response {
    result.unwrap_or_else(|rejection| *rejection)
}

pub fn store_failed(error: &StoreError, request_id: RequestId) -> Rejection {
    tracing::error!(%error, %request_id, "an admin request failed in the store");
    reject(Problem::store(error), request_id)
}

pub fn signin_of(state: &AdminState, request_id: RequestId) -> Result<&SigninService, Rejection> {
    state.services.signin.as_ref().ok_or_else(|| {
        tracing::error!(%request_id, "the admin API has no sign-in service");
        reject(Problem::unavailable(), request_id)
    })
}

pub async fn failure_key(
    signin: &SigninService,
    scope: &OrgScope,
    request_id: RequestId,
) -> Result<Arc<FailureKey>, Rejection> {
    signin.failure_key(scope).await.map_err(|error| {
        tracing::error!(%error, %request_id, "cannot open the sign-in failure key");
        let problem = if error.is_unavailable() {
            Problem::unavailable()
        } else {
            Problem::internal()
        };
        reject(problem, request_id)
    })
}

pub async fn set_password_policy(
    state: &AdminState,
    signin: &SigninService,
    scope: &OrgScope,
    request_id: RequestId,
) -> Result<PasswordPolicy, Rejection> {
    let base = signin.settings().policy;
    let stored = auth_methods::find(state.tokens.pool(), scope, DEFAULT_METHOD_ID)
        .await
        .map_err(|error| store_failed(&error, request_id))?;
    Ok(stored.map_or(base, |row| method::policy_for(base, &row.config)))
}

pub fn hash_failed(error: &HashError, request_id: RequestId) -> Rejection {
    tracing::error!(%error, %request_id, "cannot hash an administrator-set password");
    match error {
        HashError::Busy => reject(Problem::unavailable(), request_id),
        HashError::TooLong => reject(
            Problem::invalid_field("password.value", FieldErrorCode::TooLong),
            request_id,
        ),
        _ => reject(Problem::internal(), request_id),
    }
}

pub fn actor(state: &AdminState, context: &AdminContext, parts: &Parts) -> Actor {
    let request_id = parts
        .extensions
        .get::<RequestId>()
        .copied()
        .unwrap_or_default();
    let peer = parts.extensions.get::<PeerAddr>().copied();
    Actor {
        user_id: context.user_id,
        request_id,
        address: request::client_address(state, &parts.headers, peer),
    }
}
