use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use hail_proto::credentials::CredentialsResponse;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::STORE_TIMEOUT;
use super::refusal::Refusal;
use crate::api::JSON;
use crate::auth::AuthContext;
use crate::secrets::{PURPOSE_SIP_ACCOUNT, SecretError, SecretRef, SecretStore};
use crate::store::StoreError;

pub(super) const UNREADABLE_PASSWORD: &str = "the password of an account cannot be read";
const MAX_ESCAPE_BYTES: usize = 6;
const ENVELOPE_BYTES: usize = 128;

fn secret_failure(account_id: Uuid, error: &SecretError) -> Refusal {
    match error {
        SecretError::NotFound => {
            tracing::error!(%account_id, reason = "not_found", "{UNREADABLE_PASSWORD}");
            Refusal::SecretFailed
        }
        SecretError::Authentication => {
            tracing::error!(%account_id, reason = "authentication", "{UNREADABLE_PASSWORD}");
            Refusal::SecretFailed
        }
        SecretError::Database(StoreError::Unavailable(_)) => {
            tracing::error!(%account_id, reason = "database_unavailable", "{UNREADABLE_PASSWORD}");
            Refusal::Unavailable
        }
        other => {
            tracing::error!(%account_id, reason = %other, "{UNREADABLE_PASSWORD}");
            Refusal::SecretFailed
        }
    }
}

pub(super) async fn read_password(
    secrets: &dyn SecretStore,
    context: &AuthContext,
    reference: &SecretRef,
    account_id: Uuid,
) -> Result<Secret, Refusal> {
    let read = secrets.get(context.scope(), PURPOSE_SIP_ACCOUNT, reference);
    let mut plaintext = match tokio::time::timeout(STORE_TIMEOUT, read).await {
        Ok(Ok(plaintext)) => plaintext,
        Ok(Err(error)) => return Err(secret_failure(account_id, &error)),
        Err(_) => {
            tracing::error!(%account_id, reason = "timeout", "{UNREADABLE_PASSWORD}");
            return Err(Refusal::Unavailable);
        }
    };
    match String::from_utf8(std::mem::take(&mut *plaintext)) {
        Ok(password) => Ok(Secret::new(password)),
        Err(error) => {
            drop(Zeroizing::new(error.into_bytes()));
            tracing::error!(%account_id, reason = "not_utf8", "{UNREADABLE_PASSWORD}");
            Err(Refusal::SecretFailed)
        }
    }
}

pub(super) fn encode(
    response: CredentialsResponse,
    account_id: Uuid,
) -> Result<Zeroizing<Vec<u8>>, Refusal> {
    if let Err(error) = response.validate() {
        tracing::error!(%account_id, %error, "a credentials response failed validation");
        return Err(Refusal::Internal);
    }
    let escaped =
        response.account_id.len() + response.auth_user.len() + response.password.expose().len();
    let mut body = Zeroizing::new(Vec::with_capacity(
        escaped
            .saturating_mul(MAX_ESCAPE_BYTES)
            .saturating_add(ENVELOPE_BYTES),
    ));
    match serde_json::to_writer(&mut *body, &response) {
        Ok(()) => Ok(body),
        Err(error) => {
            tracing::error!(%account_id, category = ?error.classify(), "cannot encode a credentials response");
            Err(Refusal::Internal)
        }
    }
}

pub(super) fn respond(body: Zeroizing<Vec<u8>>) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
        Body::from(Bytes::from_owner(body)),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use hail_proto::profile::CredentialMode;

    use super::*;

    fn response(account_id: Uuid, mode: CredentialMode) -> CredentialsResponse {
        CredentialsResponse {
            account_id: account_id.to_string(),
            mode,
            auth_user: "1001\u{1}".to_owned(),
            password: Secret::new("\u{1}\u{2}\"\\x"),
            realm: None,
            expires_at: None,
        }
    }

    #[test]
    fn encoding_validates_and_never_outgrows_the_wiped_buffer() {
        let account_id = Uuid::now_v7();
        let body = encode(response(account_id, CredentialMode::Static), account_id).unwrap();
        assert_eq!(
            body.capacity(),
            (36 + 5 + 5) * MAX_ESCAPE_BYTES + ENVELOPE_BYTES
        );
        let parsed: CredentialsResponse = serde_json::from_slice(&body).unwrap();
        assert!(parsed == response(account_id, CredentialMode::Static));
        assert!(matches!(
            encode(response(account_id, CredentialMode::Ephemeral), account_id),
            Err(Refusal::Internal)
        ));
    }

    #[tokio::test]
    async fn the_response_body_is_the_encoded_buffer_itself() {
        let account_id = Uuid::now_v7();
        let body = encode(response(account_id, CredentialMode::Static), account_id).unwrap();
        let address = body.as_ptr();
        let response = respond(body);
        assert_eq!(response.headers()[header::CONTENT_TYPE], JSON);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(bytes.as_ptr(), address);
    }
}
