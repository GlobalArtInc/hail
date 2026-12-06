use std::time::Duration;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{WebSocket, WebSocketUpgrade};
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::auth::FormBody;
use hail_proto::events::EventsQuery;
use tokio::time::Instant;

use super::Events;
use super::hub::Refusal;
use super::resume;
use super::socket::Connection;
use crate::auth::{self, AuthContext, problem};
use crate::store::StoreError;
use crate::store::events::{self as journal, Reader};
use crate::tokens::jwt::CLOCK_LEEWAY_SECS;

const TOKEN_PARAMETER: &str = "access_token";
const RETRY_AFTER_SECS: &str = "5";
const WEBSOCKET: &str = "websocket";

fn with_retry_after(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::RETRY_AFTER,
        HeaderValue::from_static(RETRY_AFTER_SECS),
    );
    response
}

fn refused(refusal: Refusal) -> Response {
    tracing::debug!(reason = refusal.label(), "event stream refused");
    match refusal {
        Refusal::Session | Refusal::User => with_retry_after(problem(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_connections",
            "Too many event streams are open for this account",
        )),
        Refusal::Full | Refusal::Closing => auth::unavailable(),
    }
}

fn not_upgradable(rejection: &WebSocketUpgradeRejection) -> Response {
    let status = match rejection.status() {
        StatusCode::METHOD_NOT_ALLOWED => StatusCode::METHOD_NOT_ALLOWED,
        StatusCode::UPGRADE_REQUIRED => StatusCode::UPGRADE_REQUIRED,
        _ => StatusCode::BAD_REQUEST,
    };
    let mut response = problem(
        status,
        "websocket_required",
        "This endpoint accepts only a WebSocket upgrade",
    );
    if status == StatusCode::UPGRADE_REQUIRED {
        response
            .headers_mut()
            .insert(header::UPGRADE, HeaderValue::from_static(WEBSOCKET));
    }
    response
}

fn invalid_query(title: &str) -> Response {
    problem(StatusCode::BAD_REQUEST, "invalid_request", title)
}

fn store_failure(error: &StoreError) -> Response {
    tracing::error!(%error, "cannot open an event stream");
    auth::unavailable()
}

fn store_timeout() -> Response {
    tracing::error!("cannot open an event stream: the database did not answer in time");
    auth::unavailable()
}

fn carries_token(query: &str) -> bool {
    query
        .split('&')
        .filter_map(|pair| pair.split('=').next())
        .any(|name| name.eq_ignore_ascii_case(TOKEN_PARAMETER))
}

fn deadline(events: &Events, context: &AuthContext) -> Instant {
    let until = context.access_expires_at() + time::Duration::seconds(CLOCK_LEEWAY_SECS)
        - events.tokens().now();
    Instant::now() + Duration::try_from(until).unwrap_or(Duration::ZERO)
}

pub(super) async fn connect(
    State(events): State<Events>,
    context: AuthContext,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if events.foreign_origin(&headers) {
        return problem(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "The event stream does not accept requests from this origin",
        );
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return not_upgradable(&rejection),
    };
    let query = query.unwrap_or_default();
    if carries_token(&query) {
        return invalid_query("Access tokens are accepted only in the Authorization header");
    }
    let requested = match EventsQuery::from_form(&query) {
        Ok(parsed) => parsed.last_event_id,
        Err(_) => return invalid_query("The query string is invalid"),
    };
    let subscription = match events.hub().admit(context.user_id(), context.session_id()) {
        Ok(subscription) => subscription,
        Err(refusal) => return refused(refusal),
    };
    let settings = events.settings();
    let scope = context.scope().clone();
    let position = tokio::time::timeout(
        settings.store_timeout,
        journal::position(events.pool(), &scope, context.user_id()),
    )
    .await;
    let position = match position {
        Ok(Ok(position)) => position,
        Ok(Err(error)) => return store_failure(&error),
        Err(_) => return store_timeout(),
    };
    let live = tokio::time::timeout(
        settings.store_timeout,
        events.still_live(&scope, context.session_id()),
    )
    .await;
    match live {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => return auth::invalid_token(),
        Ok(Err(error)) => return store_failure(&error),
        Err(_) => return store_timeout(),
    }
    let connection = Connection {
        expires: deadline(&events, &context),
        start: resume::start(requested.as_deref(), position),
        reader: Reader {
            user_id: context.user_id(),
            session_id: context.session_id(),
            device_id: context.device_id(),
        },
        scope,
        subscription,
        events: events.clone(),
    };
    upgrade
        .read_buffer_size(settings.max_message_bytes)
        .max_message_size(settings.max_message_bytes)
        .max_frame_size(settings.max_message_bytes)
        .write_buffer_size(0)
        .max_write_buffer_size(settings.max_write_buffer_bytes)
        .on_failed_upgrade(|error| tracing::debug!(%error, "the event stream upgrade failed"))
        .on_upgrade(move |socket: WebSocket| connection.run(socket))
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_parameter_is_found_under_any_case() {
        assert!(carries_token("access_token=abc"));
        assert!(carries_token("last_event_id=4&ACCESS_TOKEN="));
        assert!(carries_token("access_token"));
        assert!(!carries_token("last_event_id=4&token=abc"));
        assert!(!carries_token(""));
    }
}
