use axum::extract::{FromRequestParts, MatchedPath, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};
use axum::middleware::Next;
use axum::response::Response;
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use uuid::Uuid;

use super::cookie::{self, Lookup};
use super::csrf;
use super::problem::{Problem, RequestId};
use super::{ADMIN_PREFIX, AdminState, SESSION_PATH};
use crate::api::never_cached;
use crate::http::OwnCacheControl;
use crate::store::admin_roles::AdminRole;
use crate::store::{OrgScope, StoreError, console_sessions};
use crate::tokens::console_secret_hash;

#[derive(Debug, Clone)]
pub struct AdminContext {
    pub scope: OrgScope,
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub roles: Vec<AdminRole>,
    pub csrf_token: Secret,
}

impl<S> FromRequestParts<S> for AdminContext
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<AdminContext, Response> {
        let request_id = parts
            .extensions
            .get::<RequestId>()
            .copied()
            .unwrap_or_default();
        parts
            .extensions
            .get::<AdminContext>()
            .cloned()
            .ok_or_else(|| Problem::unauthenticated(None).respond(request_id))
    }
}

enum Denied {
    Unauthenticated(&'static str),
    Failed(StoreError),
}

async fn authenticate(state: &AdminState, headers: &HeaderMap) -> Result<AdminContext, Denied> {
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(Denied::Unauthenticated("authorization_header"));
    }
    let secret = match cookie::find(headers, state.settings.cookie_name()) {
        Lookup::Found(secret) => Secret::new(secret),
        Lookup::Missing => return Err(Denied::Unauthenticated("no_cookie")),
        Lookup::Ambiguous => return Err(Denied::Unauthenticated("ambiguous_cookie")),
    };
    let Some(hash) = console_secret_hash(secret.expose()) else {
        return Err(Denied::Unauthenticated("malformed_cookie"));
    };
    let scope = match state.tokens.scope().await {
        Ok(scope) => scope,
        Err(StoreError::NoOrganisation) => return Err(Denied::Unauthenticated("no_organisation")),
        Err(error) => return Err(Denied::Failed(error)),
    };
    let found = console_sessions::authorization(state.tokens.pool(), &scope, &hash)
        .await
        .map_err(Denied::Failed)?
        .ok_or(Denied::Unauthenticated("unknown_session"))?;
    let session = &found.session;
    if session.client_id != ClientId::Console.as_str() || session.device_id.is_some() {
        return Err(Denied::Unauthenticated("not_a_console_session"));
    }
    if !session.is_live(state.tokens.now()) {
        return Err(Denied::Unauthenticated("session"));
    }
    if !found.user_active {
        return Err(Denied::Unauthenticated("user"));
    }
    Ok(AdminContext {
        scope,
        user_id: session.user_id,
        session_id: session.id,
        email: found.email,
        display_name: found.display_name,
        roles: found.roles,
        csrf_token: csrf::token(secret.expose()),
    })
}

fn offers_sign_in(method: &Method, path: Option<&str>) -> bool {
    csrf::is_safe(method) && path == Some(SESSION_PATH)
}

fn is_admin_path(path: &str) -> bool {
    path.strip_prefix(ADMIN_PREFIX)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub async fn require(State(state): State<AdminState>, request: Request, next: Next) -> Response {
    if !is_admin_path(request.uri().path()) {
        return next.run(request).await;
    }
    let path = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned());
    let response = guarded(&state, path, request, next).await;
    if response.extensions().get::<OwnCacheControl>().is_some() {
        return response;
    }
    never_cached(response).await
}

async fn guarded(
    state: &AdminState,
    path: Option<String>,
    mut request: Request,
    next: Next,
) -> Response {
    let request_id = RequestId::new();
    request.extensions_mut().insert(request_id);
    let method = request.method().clone();
    let context = match authenticate(state, request.headers()).await {
        Ok(context) => context,
        Err(Denied::Unauthenticated(reason)) => {
            tracing::debug!(%request_id, reason, "admin request without a usable console session");
            let sign_in_url =
                offers_sign_in(&method, path.as_deref()).then_some(state.sign_in_url.as_ref());
            return Problem::unauthenticated(sign_in_url).respond(request_id);
        }
        Err(Denied::Failed(error)) => {
            tracing::error!(%request_id, %error, "cannot check a console session");
            return Problem::store(&error).respond(request_id);
        }
    };
    let required = state.required_role(&method, path.as_deref());
    if !context.roles.contains(&required) {
        tracing::debug!(%request_id, user_id = %context.user_id, role = required.as_str(), "admin request without the required role");
        return Problem::forbidden().respond(request_id);
    }
    if !csrf::is_safe(&method)
        && let Err(failure) = csrf::check(request.headers(), &state.origin, &context.csrf_token)
    {
        tracing::debug!(%request_id, user_id = %context.user_id, check = failure.label(), "admin request failed the CSRF check");
        return Problem::csrf_invalid().respond(request_id);
    }
    request.extensions_mut().insert(context);
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::is_admin_path;

    #[test]
    fn every_path_below_the_admin_prefix_is_guarded() {
        for path in [
            "/api/v1/admin",
            "/api/v1/admin/",
            "/api/v1/admin/session",
            "/api/v1/admin/users/1/reset-password",
        ] {
            assert!(is_admin_path(path), "{path}");
        }
        for path in [
            "/api/v1/administrators",
            "/api/v1/me/profile",
            "/console/sign-in",
            "/api/v1",
            "/",
        ] {
            assert!(!is_admin_path(path), "{path}");
        }
    }
}
