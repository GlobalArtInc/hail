use axum::http::{Method, StatusCode};
use axum::response::Response;
use ring::hmac;
use serde_json::Value;
use sqlx::PgExecutor;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::wire::{json_response, replayed};
use crate::store::admin_idempotency::{self, IdempotencyKey, StoredResponse};
use crate::store::{OrgScope, StoreError};

pub const LIFETIME_SECS: i64 = 24 * 60 * 60;
const PURGE_BATCH: i64 = 100;
const LABEL: &[u8] = b"hail-admin-idempotency\n";

#[derive(Debug, Clone)]
pub struct Idempotency {
    key: IdempotencyKey,
    fingerprint: [u8; 32],
}

pub enum Earlier {
    Replay(Response),
    Conflict,
}

fn fingerprint(secret: &[u8], method: &Method, path: &str, body: &[u8]) -> [u8; 32] {
    let signing = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let mut state = hmac::Context::with_key(&signing);
    state.update(LABEL);
    state.update(method.as_str().as_bytes());
    state.update(b"\n");
    state.update(path.as_bytes());
    state.update(b"\n");
    state.update(body);
    let mut fingerprint = [0u8; 32];
    fingerprint.copy_from_slice(state.sign().as_ref());
    fingerprint
}

impl Idempotency {
    pub fn new(
        context: &AdminContext,
        key: Uuid,
        method: &Method,
        path: &str,
        body: &[u8],
    ) -> Idempotency {
        Idempotency {
            key: IdempotencyKey {
                session_id: context.session_id,
                key,
            },
            fingerprint: fingerprint(context.csrf_token.expose().as_bytes(), method, path, body),
        }
    }

    fn judge(&self, stored: StoredResponse, request_id: RequestId) -> Option<Earlier> {
        if !bool::from(stored.fingerprint.as_slice().ct_eq(&self.fingerprint)) {
            return Some(Earlier::Conflict);
        }
        let (Some(status), Some(body)) = (stored.status, stored.body) else {
            return None;
        };
        let status = u16::try_from(status)
            .ok()
            .and_then(|status| StatusCode::from_u16(status).ok())?;
        let etag = body
            .get("etag")
            .or_else(|| body.get("user").and_then(|user| user.get("etag")))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let response = json_response(status, &body, etag.as_deref(), request_id);
        Some(Earlier::Replay(replayed(response)))
    }

    pub async fn earlier<'c>(
        &self,
        db: impl PgExecutor<'c>,
        scope: &OrgScope,
        request_id: RequestId,
    ) -> Result<Option<Earlier>, StoreError> {
        let stored = admin_idempotency::find(db, scope, &self.key).await?;
        Ok(stored.and_then(|stored| self.judge(stored, request_id)))
    }

    pub async fn claim(
        &self,
        tx: &mut sqlx::PgConnection,
        scope: &OrgScope,
        request_id: RequestId,
    ) -> Result<Option<Earlier>, StoreError> {
        admin_idempotency::purge_expired(&mut *tx, scope, PURGE_BATCH).await?;
        if admin_idempotency::claim(&mut *tx, scope, &self.key, &self.fingerprint, LIFETIME_SECS)
            .await?
        {
            return Ok(None);
        }
        let stored = admin_idempotency::find(&mut *tx, scope, &self.key).await?;
        Ok(Some(
            stored
                .and_then(|stored| self.judge(stored, request_id))
                .unwrap_or(Earlier::Conflict),
        ))
    }

    pub async fn record<'c>(
        &self,
        db: impl PgExecutor<'c>,
        scope: &OrgScope,
        status: StatusCode,
        body: &Value,
    ) -> Result<(), StoreError> {
        admin_idempotency::record(db, scope, &self.key, status.as_u16(), body).await
    }
}

impl Earlier {
    pub fn respond(self, request_id: RequestId) -> Response {
        match self {
            Earlier::Replay(response) => response,
            Earlier::Conflict => Problem::coded_conflict(
                "idempotency_conflict",
                "The Idempotency-Key was already used with another request",
            )
            .respond(request_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_binds_the_session_secret_method_path_and_body() {
        let path = "/api/v1/admin/sip-accounts/a/assignments";
        let body = br#"{"assignee":{"type":"user","id":"u"}}"#;
        let base = fingerprint(b"session-a", &Method::POST, path, body);
        assert_eq!(base, fingerprint(b"session-a", &Method::POST, path, body));
        for other in [
            fingerprint(b"session-b", &Method::POST, path, body),
            fingerprint(b"session-a", &Method::PUT, path, body),
            fingerprint(
                b"session-a",
                &Method::POST,
                "/api/v1/admin/sip-accounts/b/assignments",
                body,
            ),
            fingerprint(b"session-a", &Method::POST, path, b"{}"),
        ] {
            assert_ne!(base, other);
        }
    }
}
