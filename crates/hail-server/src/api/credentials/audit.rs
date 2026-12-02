use std::time::Instant;

use serde_json::{Value, json};
use uuid::Uuid;

use super::refusal::Refusal;
use super::{CredentialsState, STORE_TIMEOUT};
use crate::auth::AuthContext;
use crate::store::audit::{self, NewAuditEvent};

const DELIVERED_ACTION: &str = "credentials_delivered";
const DENIED_ACTION: &str = "credentials_denied";

fn audit_event(
    context: &AuthContext,
    action: &str,
    account: Option<Uuid>,
    details: Value,
) -> NewAuditEvent {
    NewAuditEvent {
        actor: format!("user:{}", context.user_id()),
        action: action.to_owned(),
        target: account.map(|id| format!("sip_account:{id}")),
        details,
    }
}

pub(super) async fn record_delivery(
    state: &CredentialsState,
    context: &AuthContext,
    device_id: Uuid,
    account_id: Uuid,
) -> Result<(), Refusal> {
    let event = audit_event(
        context,
        DELIVERED_ACTION,
        Some(account_id),
        json!({
            "session_id": context.session_id().to_string(),
            "device_id": device_id.to_string(),
            "client_id": context.client_id().as_str(),
            "mode": "static",
        }),
    );
    let append = audit::append(state.tokens.pool(), context.scope(), &event);
    match tokio::time::timeout(STORE_TIMEOUT, append).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => {
            tracing::error!(%account_id, %error, "cannot audit a credential delivery, so it is withheld");
            Err(Refusal::AuditFailed)
        }
        Err(_) => {
            tracing::error!(%account_id, "auditing a credential delivery timed out, so it is withheld");
            Err(Refusal::AuditFailed)
        }
    }
}

pub(super) async fn record_denial(
    state: &CredentialsState,
    context: &AuthContext,
    account: Option<Uuid>,
    cause: &'static str,
) {
    if !state
        .api
        .limiter
        .audit_denial(context.session_id(), Instant::now())
    {
        state.api.metrics.unaudited_denial();
        tracing::debug!(
            cause,
            "a refused credential request exceeded the audit rate"
        );
        return;
    }
    let event = audit_event(
        context,
        DENIED_ACTION,
        account,
        json!({
            "reason": cause,
            "session_id": context.session_id().to_string(),
            "device_id": context.device_id().map(|id| id.to_string()),
            "client_id": context.client_id().as_str(),
        }),
    );
    let append = audit::append(state.tokens.pool(), context.scope(), &event);
    match tokio::time::timeout(STORE_TIMEOUT, append).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::error!(%error, cause, "cannot audit a refused credential request");
        }
        Err(_) => tracing::error!(cause, "auditing a refused credential request timed out"),
    }
}
