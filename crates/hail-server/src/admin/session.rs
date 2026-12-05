use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use super::AdminState;
use super::cookie::{self, SameSite};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};

const JSON: &str = "application/json";

#[derive(Serialize)]
struct AdminIdentity<'a> {
    id: String,
    email: &'a str,
    display_name: &'a str,
    roles: Vec<&'static str>,
}

#[derive(Serialize)]
struct ServerInfo<'a> {
    version: &'static str,
    address: &'a str,
}

#[derive(Serialize)]
struct SessionBody<'a> {
    admin: AdminIdentity<'a>,
    csrf_token: &'a str,
    dev_mode: bool,
    organisation_name: &'a str,
    server: ServerInfo<'a>,
}

pub async fn show(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
) -> Response {
    let body = SessionBody {
        admin: AdminIdentity {
            id: context.user_id.to_string(),
            email: &context.email,
            display_name: context.display_name.as_deref().unwrap_or(&context.email),
            roles: context.roles.iter().map(|role| role.as_str()).collect(),
        },
        csrf_token: context.csrf_token.expose(),
        dev_mode: state.dev_mode,
        organisation_name: &state.organisation_name,
        server: ServerInfo {
            version: env!("CARGO_PKG_VERSION"),
            address: &state.server_address,
        },
    };
    match serde_json::to_vec(&body) {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
            bytes,
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot encode the console session");
            Problem::internal().respond(request_id)
        }
    }
}

pub async fn sign_out(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
) -> Response {
    if let Err(error) = state
        .tokens
        .close_console_session(&context.scope, context.user_id, context.session_id)
        .await
    {
        tracing::error!(%error, %request_id, "cannot end a console session");
        return Problem::token(&error).respond(request_id);
    }
    match cookie::clear(state.settings.cookie_name(), SameSite::Strict) {
        Ok(cleared) => (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cleared)]).into_response(),
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot build the cookie that ends a console session");
            StatusCode::NO_CONTENT.into_response()
        }
    }
}

pub async fn not_implemented(request_id: RequestId, _: AdminContext) -> Response {
    Problem::not_implemented().respond(request_id)
}

pub async fn not_found(request_id: RequestId, _: AdminContext) -> Response {
    Problem::not_found().respond(request_id)
}
