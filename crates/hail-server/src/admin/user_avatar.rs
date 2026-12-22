use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{FromRequest, Path, RawQuery, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use hail_proto::events::EventType;
use sqlx::PgConnection;
use uuid::Uuid;

use super::AdminState;
use super::audit_log::{self, Actor, Change};
use super::common::{actor, failure_key, respond, signin_of, store_failed};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use super::users::detail;
use crate::api::Admission;
use crate::avatar::{self, AvatarError, AvatarFormat, response};
use crate::http::BODY_TIMEOUT;
use crate::store::admin_users::LockedUser;
use crate::store::avatars::{self, NewUpload};
use crate::store::{OrgScope, StoreError, admin_groups, admin_user_changes, admin_users, events};

pub const UPLOADS_PER_MINUTE: u32 = 30;
pub const TRACKED_ADMINISTRATORS: usize = 10_000;

pub async fn show(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    respond(
        show_avatar(
            &state,
            request_id,
            &context,
            &id,
            query.as_deref(),
            &headers,
        )
        .await,
    )
}

async fn show_avatar(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    query: Option<&str>,
    headers: &HeaderMap,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let pool = state.tokens.pool();
    let failed = |error: StoreError| store_failed(&error, request_id);
    let missing = || reject(Problem::avatar_not_found(), request_id);
    if headers.contains_key(header::IF_NONE_MATCH) {
        let found = avatars::version_for_user(pool, &context.scope, id)
            .await
            .map_err(failed)?;
        let Some(version) = found else {
            return Err(missing());
        };
        if let Some(unchanged) = response::unchanged(&version, query, headers) {
            return Ok(unchanged);
        }
    }
    let found = avatars::for_user(pool, &context.scope, id)
        .await
        .map_err(failed)?;
    let Some(stored) = found else {
        return Err(missing());
    };
    response::image(stored, query, headers).ok_or_else(|| {
        tracing::error!(%request_id, "a stored avatar version cannot be sent as an ETag");
        reject(Problem::internal(), request_id)
    })
}

fn declared(headers: &HeaderMap) -> Option<AvatarFormat> {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    AvatarFormat::from_content_type(value.to_str().ok()?).ok()
}

fn refused(error: AvatarError, request_id: RequestId) -> Rejection {
    let problem = match error {
        AvatarError::UnsupportedFormat => Problem::avatar_unsupported_format(),
        AvatarError::TooLarge => Problem::avatar_too_large(),
        AvatarError::DimensionsOutOfRange => Problem::avatar_dimensions(),
        AvatarError::Invalid => Problem::avatar_invalid(),
        AvatarError::Busy => {
            tracing::warn!(%request_id, "no picture processing slot became free in time");
            Problem::avatar_busy()
        }
        AvatarError::Timeout => {
            tracing::error!(%request_id, "an uploaded picture took longer than the processing deadline");
            Problem::avatar_busy()
        }
        AvatarError::Failed => {
            tracing::error!(%request_id, %error, "an uploaded picture could not be processed");
            Problem::internal()
        }
    };
    reject(problem, request_id)
}

async fn read_image(
    state: &AdminState,
    request_id: RequestId,
    request: Request,
) -> Result<Bytes, Rejection> {
    let Ok(_permit) = state.services.readers.try_acquire() else {
        return Err(reject(Problem::unavailable(), request_id));
    };
    match tokio::time::timeout(BODY_TIMEOUT, Bytes::from_request(request, &())).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(rejection)) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            Err(reject(Problem::avatar_too_large(), request_id))
        }
        Ok(Err(_)) => Err(reject(
            Problem::bad_request("The request body is unreadable"),
            request_id,
        )),
        Err(_) => Err(reject(
            Problem::bad_request("The request body did not arrive in time"),
            request_id,
        )),
    }
}

fn named(user: LockedUser) -> String {
    user.display_name.unwrap_or(user.email)
}

async fn changed(
    connection: &mut PgConnection,
    scope: &OrgScope,
    actor: &Actor,
    id: Uuid,
    change: Change,
) -> Result<(), StoreError> {
    admin_user_changes::bump_user(&mut *connection, scope, id).await?;
    events::users_changed(&mut *connection, scope, EventType::ProfileChanged, &[id]).await?;
    audit_log::record(connection, scope, actor, change).await
}

pub async fn upload(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(set_avatar(&state, request_id, &context, &id, request).await)
}

async fn set_avatar(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let Some(format) = declared(request.headers()) else {
        return Err(reject(Problem::avatar_unsupported_format(), request_id));
    };
    if let Admission::Limit { retry_after_secs } =
        state.avatar_uploads.admit(context.user_id, Instant::now())
    {
        return Err(reject(Problem::rate_limited(retry_after_secs), request_id));
    }
    let scope = &context.scope;
    let failed = |error: StoreError| store_failed(&error, request_id);
    if !admin_groups::user_exists(state.tokens.pool(), scope, id)
        .await
        .map_err(failed)?
    {
        return Err(reject(Problem::not_found(), request_id));
    }
    let signin = signin_of(state, request_id)?;
    let (parts, body) = request.into_parts();
    let actor = actor(state, context, &parts);
    let bytes = read_image(state, request_id, Request::from_parts(parts, body)).await?;
    let image = avatar::normalize(Vec::from(bytes), format)
        .await
        .map_err(|error| refused(error, request_id))?;
    let version = avatar::upload_version(&image);
    let key = failure_key(signin, scope, request_id).await?;
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some(target) = admin_users::lock_no_key_update(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    let current = avatars::upload_version(&mut tx, scope, id)
        .await
        .map_err(failed)?;
    if current.as_deref() != Some(version.as_str()) {
        let upload = NewUpload {
            image: image.jpeg(),
            version: &version,
            updated_by: context.user_id,
        };
        avatars::set_upload(&mut tx, scope, id, &upload)
            .await
            .map_err(failed)?;
        let change = Change::new(audit_log::USER_AVATAR_SET, audit_log::user_target(id))
            .param("user", named(target))
            .param("version", version.clone())
            .param("bytes", image.size().to_string());
        changed(&mut tx, scope, &actor, id, change)
            .await
            .map_err(failed)?;
    }
    let Some(shown) = detail(state, &mut tx, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(failed(StoreError::NotFound));
    };
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = shown.user.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &shown,
        Some(&etag),
        request_id,
    ))
}

pub async fn clear(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    respond(clear_avatar(&state, request_id, &context, &id, request).await)
}

async fn clear_avatar(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    id: &str,
    request: Request,
) -> Result<Response, Rejection> {
    let id = request::parse_id(id, request_id)?;
    let (parts, _) = request.into_parts();
    let actor = actor(state, context, &parts);
    let signin = signin_of(state, request_id)?;
    let scope = &context.scope;
    let key = failure_key(signin, scope, request_id).await?;
    let failed = |error: StoreError| store_failed(&error, request_id);
    let mut tx = state
        .tokens
        .pool()
        .begin()
        .await
        .map_err(|error| failed(error.into()))?;
    let Some(target) = admin_users::lock_no_key_update(&mut tx, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(reject(Problem::not_found(), request_id));
    };
    if avatars::clear_upload(&mut tx, scope, id)
        .await
        .map_err(failed)?
    {
        let change = Change::new(audit_log::USER_AVATAR_CLEARED, audit_log::user_target(id))
            .param("user", named(target));
        changed(&mut tx, scope, &actor, id, change)
            .await
            .map_err(failed)?;
    }
    let Some(shown) = detail(state, &mut tx, signin, &key, scope, id)
        .await
        .map_err(failed)?
    else {
        return Err(failed(StoreError::NotFound));
    };
    tx.commit().await.map_err(|error| failed(error.into()))?;
    let etag = shown.user.etag.clone();
    Ok(request::json(
        StatusCode::OK,
        &shown,
        Some(&etag),
        request_id,
    ))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use axum::body::to_bytes;
    use serde_json::Value;

    use super::*;

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn logged(error: AvatarError, request_id: RequestId) -> String {
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || drop(refused(error, request_id)));
        let text = captured.0.lock().unwrap().clone();
        String::from_utf8(text).unwrap()
    }

    #[test]
    fn a_busy_pool_and_a_missed_deadline_are_logged_apart() {
        let request_id = RequestId::new();
        let busy = logged(AvatarError::Busy, request_id);
        let late = logged(AvatarError::Timeout, request_id);
        for line in [&busy, &late] {
            assert!(line.contains(&request_id.to_string()), "{line}");
        }
        assert!(busy.contains("slot"), "{busy}");
        assert!(late.contains("deadline"), "{late}");
        assert_ne!(busy, late);
    }

    #[tokio::test]
    async fn every_processing_error_answers_its_contracted_problem() {
        let cases = [
            (
                AvatarError::UnsupportedFormat,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "avatar_unsupported_format",
                None,
            ),
            (
                AvatarError::TooLarge,
                StatusCode::PAYLOAD_TOO_LARGE,
                "avatar_too_large",
                None,
            ),
            (
                AvatarError::DimensionsOutOfRange,
                StatusCode::UNPROCESSABLE_ENTITY,
                "avatar_dimensions",
                None,
            ),
            (
                AvatarError::Invalid,
                StatusCode::UNPROCESSABLE_ENTITY,
                "avatar_invalid",
                None,
            ),
            (
                AvatarError::Busy,
                StatusCode::SERVICE_UNAVAILABLE,
                "avatar_busy",
                Some("2"),
            ),
            (
                AvatarError::Timeout,
                StatusCode::SERVICE_UNAVAILABLE,
                "avatar_busy",
                Some("2"),
            ),
            (
                AvatarError::Failed,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                None,
            ),
        ];
        for (error, status, code, retry_after) in cases {
            let response = *refused(error, RequestId::new());
            assert_eq!(response.status(), status, "{error:?}");
            assert_eq!(
                response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .map(|value| value.to_str().unwrap()),
                retry_after,
                "{error:?}"
            );
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["code"], code, "{error:?}");
        }
    }
}
