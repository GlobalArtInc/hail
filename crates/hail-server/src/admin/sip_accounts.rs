use std::sync::Arc;

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use hail_proto::problem::{FieldError, FieldErrorCode};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::AdminState;
use super::call::{Call, Doing, Refusal, params};
use super::guard::AdminContext;
use super::idempotency::Idempotency;
use super::problem::{Problem, RequestId};
use super::secret_calls::{SecretTrouble, bounded};
use super::sip_account_views::{AccountInput, account_etag, load, parse_account, target};
use super::sip_rules::aor;
use super::wire::{
    Precondition, idempotency_key, json_response, matches, path_id, read_json, wipe,
};
use crate::secrets::{PURPOSE_SIP_ACCOUNT, SecretRef, SecretStore};
use crate::store::sip_admin_accounts::{self, AccountChange};
use crate::store::{StoreError, audit, sip_admin_servers};

pub(super) type Secrets = Option<Extension<Arc<dyn SecretStore>>>;

pub(super) fn user_taken() -> Refusal {
    Refusal::Problem(Problem::conflict(vec![FieldError::new(
        "user",
        FieldErrorCode::Taken,
    )]))
}

pub(super) fn unknown_server() -> Refusal {
    Refusal::Problem(Problem::validation(vec![FieldError::new(
        "sip_server_id",
        FieldErrorCode::Invalid,
    )]))
}

pub(super) fn secret_failure(call: &Call, error: &SecretTrouble, doing: &'static str) -> Response {
    let request_id = call.request_id;
    tracing::error!(%error, %request_id, doing, "the secret store failed during an admin change");
    if error.is_unavailable() {
        Problem::unavailable()
    } else {
        Problem::internal()
    }
    .respond(request_id)
}

pub(super) fn no_store(request_id: RequestId) -> Response {
    tracing::error!(%request_id, "an admin change needs the secret store, which is not configured");
    Problem::unavailable().respond(request_id)
}

pub(super) async fn discard(
    call: &Call,
    secrets: &dyn SecretStore,
    reference: &SecretRef,
    why: &'static str,
) {
    if let Err(error) = bounded(secrets.delete(call.scope(), PURPOSE_SIP_ACCOUNT, reference)).await
    {
        let request_id = call.request_id;
        tracing::error!(%error, %request_id, why, "a stored SIP password could not be deleted and is left without an account");
    }
}

pub(super) async fn run(
    request_id: RequestId,
    work: impl Future<Output = Response> + Send + 'static,
) -> Response {
    match tokio::spawn(work).await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!(%error, %request_id, "an admin change stopped unexpectedly");
            Problem::internal().respond(request_id)
        }
    }
}

pub async fn create(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    secrets: Secrets,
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
    let parsed = parse_account(body.fields, true);
    wipe(body.raw);
    let input = match parsed {
        Ok(input) => input,
        Err(problem) => return call.refuse(problem),
    };
    let Some(Extension(secrets)) = secrets else {
        return no_store(request_id);
    };
    let worker = call;
    run(request_id, async move {
        create_in(&worker, secrets.as_ref(), input, idempotency).await
    })
    .await
}

async fn create_in(
    call: &Call,
    secrets: &dyn SecretStore,
    mut input: AccountInput,
    idempotency: Option<Idempotency>,
) -> Response {
    let scope = call.scope();
    if let Some(idempotency) = idempotency.as_ref() {
        match idempotency
            .earlier(call.state.tokens.pool(), scope, call.request_id)
            .await
        {
            Ok(Some(earlier)) => return earlier.respond(call.request_id),
            Ok(None) => {}
            Err(error) => return call.failed(&error, "read an idempotency key"),
        }
    }
    let Some(password) = input.password.take() else {
        return call.refuse(Problem::validation(vec![FieldError::new(
            "password",
            FieldErrorCode::Required,
        )]));
    };
    let stored =
        bounded(secrets.put(scope, PURPOSE_SIP_ACCOUNT, password.expose().as_bytes())).await;
    drop(password);
    let reference = match stored {
        Ok(reference) => reference,
        Err(error) => return secret_failure(call, &error, "store a SIP password"),
    };
    match bind_new(call, &input, &reference, idempotency.as_ref()).await {
        Ok((tx, response)) => match tx.commit().await {
            Ok(()) => response,
            Err(error) => call.failed(
                &StoreError::from(error),
                "commit a new SIP account; its stored password is kept",
            ),
        },
        Err(refusal) => {
            discard(call, secrets, &reference, "the account was not created").await;
            call.finish(Err(refusal))
        }
    }
}

async fn bind_new(
    call: &Call,
    input: &AccountInput,
    reference: &SecretRef,
    idempotency: Option<&Idempotency>,
) -> Result<(Transaction<'static, Postgres>, Response), Refusal> {
    let scope = call.scope();
    let mut tx = call
        .state
        .tokens
        .pool()
        .begin()
        .await
        .doing("begin a transaction")?;
    if let Some(idempotency) = idempotency
        && let Some(earlier) = idempotency
            .claim(&mut tx, scope, call.request_id)
            .await
            .doing("claim an idempotency key")?
    {
        return Err(Refusal::Earlier(earlier));
    }
    let server = sip_admin_servers::lock(&mut *tx, scope, input.sip_server_id, false)
        .await
        .doing("lock a SIP server")?
        .ok_or_else(unknown_server)?;
    let change = AccountChange {
        sip_server_id: server.id,
        aor: aor(&input.user, &server.domain),
        auth_user: input.auth_user.clone(),
        display_name: input.display_name.clone(),
        call_display: input.call_display.clone(),
        credential_mode: input.credential_mode,
    };
    let id =
        match sip_admin_accounts::insert(&mut *tx, scope, &change, &reference.to_string()).await {
            Ok(id) => id,
            Err(StoreError::Conflict { .. }) => return Err(user_taken()),
            Err(error) => return Err(Refusal::Store("create a SIP account", error)),
        };
    let body = load(&mut tx, scope, id)
        .await
        .doing("read the new SIP account")?
        .ok_or(Refusal::Problem(Problem::internal()))?;
    let event = call.event(
        "account.created",
        target(id),
        Vec::new(),
        params([("account", &body.display_name)]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a new SIP account")?;
    let value = serde_json::to_value(&body).map_err(|_| Refusal::Problem(Problem::internal()))?;
    if let Some(idempotency) = idempotency {
        idempotency
            .record(&mut *tx, scope, StatusCode::CREATED, &value)
            .await
            .doing("record an idempotent response")?;
    }
    let response = json_response(
        StatusCode::CREATED,
        &value,
        Some(&body.etag),
        call.request_id,
    );
    Ok((tx, response))
}

pub async fn remove(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    secrets: Secrets,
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
    let Some(Extension(secrets)) = secrets else {
        return no_store(request_id);
    };
    let worker = call;
    run(request_id, async move {
        remove_in(&worker, secrets.as_ref(), id, &given).await
    })
    .await
}

async fn remove_in(call: &Call, secrets: &dyn SecretStore, id: Uuid, given: &str) -> Response {
    match delete_row(call, id, given).await {
        Ok(reference) => {
            if let Some(reference) = reference {
                discard(call, secrets, &reference, "the account was deleted").await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refusal) => call.finish(Err(refusal)),
    }
}

async fn delete_row(call: &Call, id: Uuid, given: &str) -> Result<Option<SecretRef>, Refusal> {
    let scope = call.scope();
    let mut tx = call
        .state
        .tokens
        .pool()
        .begin()
        .await
        .doing("begin a transaction")?;
    let locked = sip_admin_accounts::lock(&mut *tx, scope, id)
        .await
        .doing("lock a SIP account")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    if !matches(given, &account_etag(id, locked.revision)) {
        return Err(Refusal::Problem(Problem::precondition_failed()));
    }
    let before = load(&mut tx, scope, id)
        .await
        .doing("read a SIP account")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    sip_admin_accounts::delete(&mut *tx, scope, id)
        .await
        .doing("delete a SIP account")?;
    let event = call.event(
        "account.deleted",
        target(id),
        Vec::new(),
        params([("account", &before.display_name)]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a deleted SIP account")?;
    tx.commit().await.doing("commit a deleted SIP account")?;
    Ok(stored_ref(call, locked.secret_ref))
}

pub(super) fn stored_ref(call: &Call, text: Option<String>) -> Option<SecretRef> {
    let text = text?;
    match text.parse::<SecretRef>() {
        Ok(reference) => Some(reference),
        Err(_) => {
            let request_id = call.request_id;
            tracing::error!(%request_id, "a SIP account refers to a malformed secret reference");
            None
        }
    }
}
