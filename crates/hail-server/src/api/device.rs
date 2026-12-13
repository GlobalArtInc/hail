use axum::Extension;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Timestamp;
use hail_proto::device::{Device, DeviceStatus, DeviceUpdate, HpkeSuite, Platform};
use hail_push::ApnsHandle;
use serde_json::json;
use uuid::Uuid;

use super::{BodyReaders, DirectPush, JSON, is_json};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Field,
    Handle,
}

fn handle_accepted(handle: &str, direct: DirectPush) -> bool {
    if ApnsHandle::claims(handle) {
        return direct.0 && handle.parse::<ApnsHandle>().is_ok();
    }
    !handle.is_empty()
        && handle.chars().count() <= MAX_HANDLE_CHARS
        && !handle.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn details(update: DeviceUpdate, direct: DirectPush) -> Result<DeviceDetails, Refusal> {
    let push = match update.push {
        None => None,
        Some(push) => {
            if !handle_accepted(&push.handle, direct) {
                return Err(Refusal::Handle);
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
        model: text(update.model, MAX_MODEL_CHARS).map_err(|()| Refusal::Field)?,
        os_version: text(update.os_version, MAX_OS_VERSION_CHARS).map_err(|()| Refusal::Field)?,
        push,
    })
}

pub async fn replace(
    State(tokens): State<TokenService>,
    Extension(readers): Extension<BodyReaders>,
    Extension(direct): Extension<DirectPush>,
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
    let details = match details(update, direct) {
        Ok(details) => details,
        Err(Refusal::Field) => {
            return invalid_body("A device field is too long or contains control characters");
        }
        Err(Refusal::Handle) => {
            return invalid_body("The push handle is malformed or not accepted by this server");
        }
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

#[cfg(test)]
mod tests {
    use hail_proto::device::PushRegistration;
    use hail_proto::keys::HpkePublicKey;

    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn update(handle: &str) -> DeviceUpdate {
        DeviceUpdate {
            model: None,
            os_version: None,
            push: Some(PushRegistration {
                handle: handle.to_owned(),
                hpke_public_key: HpkePublicKey::from_bytes([7; 32]),
                hpke_suite: HpkeSuite::X25519Sha256Chacha20Poly1305,
            }),
        }
    }

    fn stored(handle: &str, direct: bool) -> Result<String, Refusal> {
        details(update(handle), DirectPush(direct)).map(|details| details.push.unwrap().handle)
    }

    #[test]
    fn direct_mode_accepts_only_well_formed_apns_handles() {
        for environment in ["sandbox", "production"] {
            let handle = format!("apns:{environment}:{TOKEN}");
            assert_eq!(stored(&handle, true), Ok(handle.clone()));
        }
        for refused in [
            format!("apns:sandbox:{}", TOKEN.to_uppercase()),
            format!("apns:sandbox:{}", &TOKEN[1..]),
            format!("apns:development:{TOKEN}"),
            "apns:".to_owned(),
        ] {
            assert_eq!(stored(&refused, true), Err(Refusal::Handle), "{refused}");
        }
    }

    #[test]
    fn apns_handles_are_refused_without_direct_mode_and_other_handles_keep_their_rules() {
        let apns = format!("apns:sandbox:{TOKEN}");
        assert_eq!(stored(&apns, false), Err(Refusal::Handle));
        for direct in [false, true] {
            assert_eq!(
                stored("relay-handle", direct),
                Ok("relay-handle".to_owned())
            );
            for refused in ["", "with space", "tab\t"] {
                assert_eq!(stored(refused, direct), Err(Refusal::Handle), "{refused:?}");
            }
            assert_eq!(
                stored(&"h".repeat(MAX_HANDLE_CHARS + 1), direct),
                Err(Refusal::Handle)
            );
        }
        let long_model = DeviceUpdate {
            model: Some("m".repeat(MAX_MODEL_CHARS + 1)),
            ..DeviceUpdate::default()
        };
        assert_eq!(
            details(long_model, DirectPush(true)).map(|_| ()),
            Err(Refusal::Field)
        );
    }
}
