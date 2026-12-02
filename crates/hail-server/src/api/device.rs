use axum::Extension;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Timestamp;
use hail_proto::device::{Device, DeviceStatus, DeviceUpdate, HpkeSuite, Platform};
use serde_json::json;
use uuid::Uuid;

use super::BodyReaders;
use crate::auth::{self, AuthContext, problem};
use crate::http::{self, BodyError};
use crate::store::audit::{self, NewAuditEvent};
use crate::store::devices::{self, DeviceDetails, DevicePush};
use crate::store::{OrgScope, StoreError, devices::Device as StoredDevice};
use crate::tokens::TokenService;

const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_MODEL_CHARS: usize = 128;
const MAX_OS_VERSION_CHARS: usize = 64;
const MAX_HANDLE_CHARS: usize = 4096;
const JSON: &str = "application/json";
const HPKE_SUITE: &str = "x25519-sha256-chacha20poly1305";
const UPDATED_ACTION: &str = "device_updated";

fn representation(device: &StoredDevice) -> Device {
    Device {
        id: device.id.to_string(),
        platform: Platform::from(device.platform.as_str()),
        app_version: device.app_version.clone(),
        core_version: device.core_version.clone(),
        model: device.model.clone(),
        os_version: device.os_version.clone(),
        status: match device.status {
            devices::DeviceStatus::Active => DeviceStatus::Active,
            devices::DeviceStatus::Revoked => DeviceStatus::Revoked,
        },
        last_seen: Timestamp::new(device.last_seen),
        push_registered: device.push.is_some(),
    }
}

fn json(status: StatusCode, device: &StoredDevice) -> Response {
    match serde_json::to_vec(&representation(device)) {
        Ok(body) => (
            status,
            [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
            body,
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot encode a device");
            problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "The server failed to process the request",
            )
        }
    }
}

fn no_device() -> Response {
    problem(
        StatusCode::NOT_FOUND,
        "no_device",
        "This session has no device",
    )
}

fn invalid_body(title: &str) -> Response {
    problem(StatusCode::BAD_REQUEST, "invalid_body", title)
}

fn store_failure(error: &StoreError) -> Response {
    tracing::error!(%error, "device request failed");
    match error {
        StoreError::Unavailable(_) => auth::unavailable(),
        _ => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "The server failed to process the request",
        ),
    }
}

fn own_device(context: &AuthContext) -> Option<(&OrgScope, Uuid, Uuid)> {
    context
        .device_id()
        .map(|device_id| (context.scope(), device_id, context.user_id()))
}

pub async fn show(State(tokens): State<TokenService>, context: AuthContext) -> Response {
    let Some((scope, device_id, user_id)) = own_device(&context) else {
        return no_device();
    };
    match devices::find(tokens.pool(), scope, device_id).await {
        Ok(Some(device)) if device.user_id == user_id => json(StatusCode::OK, &device),
        Ok(_) => no_device(),
        Err(error) => store_failure(&error),
    }
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(JSON))
}

fn text(value: Option<String>, limit: usize) -> Result<Option<String>, ()> {
    match value {
        None => Ok(None),
        Some(value) if value.is_empty() => Ok(None),
        Some(value) if value.chars().count() > limit || value.chars().any(char::is_control) => {
            Err(())
        }
        Some(value) => Ok(Some(value)),
    }
}

fn details(update: DeviceUpdate) -> Result<DeviceDetails, ()> {
    let push = match update.push {
        None => None,
        Some(push) => {
            let valid = !push.handle.is_empty()
                && push.handle.chars().count() <= MAX_HANDLE_CHARS
                && !push
                    .handle
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace());
            if !valid {
                return Err(());
            }
            let HpkeSuite::X25519Sha256Chacha20Poly1305 = push.hpke_suite;
            Some(DevicePush {
                handle: push.handle,
                hpke_public_key: *push.hpke_public_key.as_bytes(),
                hpke_suite: HPKE_SUITE.to_owned(),
            })
        }
    };
    Ok(DeviceDetails {
        model: text(update.model, MAX_MODEL_CHARS)?,
        os_version: text(update.os_version, MAX_OS_VERSION_CHARS)?,
        push,
    })
}

pub async fn replace(
    State(tokens): State<TokenService>,
    Extension(readers): Extension<BodyReaders>,
    context: AuthContext,
    request: Request,
) -> Response {
    let Some((scope, device_id, user_id)) = own_device(&context) else {
        return no_device();
    };
    let (parts, body) = request.into_parts();
    if !is_json(&parts.headers) {
        return problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "The request body must be application/json",
        );
    }
    let bytes = match http::read_body(&readers.0, body, MAX_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(BodyError::Busy) => return auth::unavailable(),
        Err(BodyError::Timeout) => {
            return problem(
                StatusCode::REQUEST_TIMEOUT,
                "body_timeout",
                "The request body was not received in time",
            );
        }
        Err(BodyError::Unreadable) => {
            return problem(
                StatusCode::PAYLOAD_TOO_LARGE,
                "body_too_large",
                "The request body is too large or unreadable",
            );
        }
    };
    let Ok(update) = serde_json::from_slice::<DeviceUpdate>(&bytes) else {
        return invalid_body("The request body is not a device update");
    };
    let Ok(details) = details(update) else {
        return invalid_body("A device field is too long or contains control characters");
    };
    match store_update(&tokens, scope, device_id, user_id, &details).await {
        Ok(device) => json(StatusCode::OK, &device),
        Err(StoreError::NotFound) => no_device(),
        Err(error) => store_failure(&error),
    }
}

async fn store_update(
    tokens: &TokenService,
    scope: &OrgScope,
    device_id: Uuid,
    user_id: Uuid,
    details: &DeviceDetails,
) -> Result<StoredDevice, StoreError> {
    let mut tx = tokens.pool().begin().await?;
    let device = devices::update_details(&mut *tx, scope, device_id, user_id, details).await?;
    audit::append(
        &mut *tx,
        scope,
        &NewAuditEvent {
            actor: format!("user:{user_id}"),
            action: UPDATED_ACTION.to_owned(),
            target: Some(format!("device:{device_id}")),
            details: json!({
                "model": device.model,
                "os_version": device.os_version,
                "push_registered": device.push.is_some(),
            }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(device)
}
