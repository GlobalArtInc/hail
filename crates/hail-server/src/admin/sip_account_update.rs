use std::sync::Arc;

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::AdminState;
use super::call::{Call, Doing, Refusal, diff, params, secret_changed};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::secret_calls::bounded;
use super::sip_account_views::{
    AccountInput, account_etag, audit_view, load, parse_account, target,
};
use super::sip_accounts::{
    Secrets, discard, no_store, run, secret_failure, stored_ref, unknown_server, user_taken,
};
use super::sip_rules::aor;
use super::wire::{Precondition, json_response, matches, path_id, read_json, wipe};
use crate::secrets::{PURPOSE_SIP_ACCOUNT, SecretRef, SecretStore};
use crate::store::sip_admin_accounts::{self, AccountChange};
use crate::store::{StoreError, audit, sip_admin_servers};

pub async fn replace(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    secrets: Secrets,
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
    let parsed = parse_account(body.fields, false);
    wipe(body.raw);
    let input = match parsed {
        Ok(input) => input,
        Err(problem) => return call.refuse(problem),
    };
    let secrets = secrets.map(|Extension(secrets)| secrets);
    if input.password.is_some() && secrets.is_none() {
        return no_store(request_id);
    }
    let worker = call;
    run(request_id, async move {
        replace_in(&worker, secrets, id, given, input).await
    })
    .await
}

async fn replace_in(
    call: &Call,
    secrets: Option<Arc<dyn SecretStore>>,
    id: Uuid,
    given: String,
    mut input: AccountInput,
) -> Response {
    let scope = call.scope();
    if let Err(refusal) = current(call, id, &given).await {
        return call.finish(Err(refusal));
    }
    let mut fresh = None;
    if let (Some(password), Some(secrets)) = (input.password.take(), secrets.as_ref()) {
        let stored =
            bounded(secrets.put(scope, PURPOSE_SIP_ACCOUNT, password.expose().as_bytes())).await;
        drop(password);
        match stored {
            Ok(reference) => fresh = Some(reference),
            Err(error) => return secret_failure(call, &error, "store a SIP password"),
        }
    }
    match change(call, id, &given, &input, fresh.as_ref()).await {
        Ok((tx, response, previous)) => match tx.commit().await {
            Ok(()) => {
                if let (Some(_), Some(previous), Some(secrets)) =
                    (fresh, previous, secrets.as_ref())
                {
                    discard(
                        call,
                        secrets.as_ref(),
                        &previous,
                        "the password was replaced",
                    )
                    .await;
                }
                response
            }
            Err(error) => call.failed(
                &StoreError::from(error),
                "commit a changed SIP account; both stored passwords are kept",
            ),
        },
        Err(refusal) => {
            if let (Some(fresh), Some(secrets)) = (fresh.as_ref(), secrets.as_ref()) {
                discard(call, secrets.as_ref(), fresh, "the account was not changed").await;
            }
            call.finish(Err(refusal))
        }
    }
}

async fn current(call: &Call, id: Uuid, given: &str) -> Result<(), Refusal> {
    let revision = sip_admin_accounts::revision(call.state.tokens.pool(), call.scope(), id)
        .await
        .doing("read a SIP account revision")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    if matches(given, &account_etag(id, revision)) {
        Ok(())
    } else {
        Err(Refusal::Problem(Problem::precondition_failed()))
    }
}

async fn change(
    call: &Call,
    id: Uuid,
    given: &str,
    input: &AccountInput,
    fresh: Option<&SecretRef>,
) -> Result<(Transaction<'static, Postgres>, Response, Option<SecretRef>), Refusal> {
    let scope = call.scope();
    let mut tx = call
        .state
        .tokens
        .pool()
        .begin()
        .await
        .doing("begin a transaction")?;
    let server = sip_admin_servers::lock(&mut *tx, scope, input.sip_server_id, false)
        .await
        .doing("lock a SIP server")?
        .ok_or_else(unknown_server)?;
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
    let update = AccountChange {
        sip_server_id: server.id,
        aor: aor(&input.user, &server.domain),
        auth_user: input.auth_user.clone(),
        display_name: input.display_name.clone(),
        call_display: input.call_display.clone(),
        credential_mode: input.credential_mode,
    };
    let fresh_text = fresh.map(ToString::to_string);
    match sip_admin_accounts::change(&mut *tx, scope, id, &update, fresh_text.as_deref()).await {
        Ok(()) => {}
        Err(StoreError::Conflict { .. }) => return Err(user_taken()),
        Err(error) => return Err(Refusal::Store("change a SIP account", error)),
    }
    let body = load(&mut tx, scope, id)
        .await
        .doing("read a changed SIP account")?
        .ok_or(Refusal::Problem(Problem::not_found()))?;
    let mut rows = diff(&audit_view(&before), &audit_view(&body));
    if fresh.is_some() {
        rows.push(secret_changed("password"));
    }
    let event = call.event(
        "account.updated",
        target(id),
        rows,
        params([("account", &body.display_name)]),
    );
    audit::append(&mut *tx, scope, &event)
        .await
        .doing("audit a changed SIP account")?;
    let previous = if fresh.is_some() {
        stored_ref(call, locked.secret_ref.clone())
    } else {
        None
    };
    let response = json_response(StatusCode::OK, &body, Some(&body.etag), call.request_id);
    Ok((tx, response, previous))
}
