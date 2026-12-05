use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hail_proto::auth::ClientId;
use hail_proto::problem::{PROBLEM_JSON, Problem};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::store::{OrgScope, StoreError};
use crate::tokens::client::{self, ClientHeaderError};
use crate::tokens::metrics::ENDPOINT_API;
use crate::tokens::{AccessError, AuthorizedSession, TokenService};

const BEARER: &str = "Bearer";
const CHALLENGE: &str = "Bearer";
const INVALID_TOKEN_CHALLENGE: &str = r#"Bearer error="invalid_token""#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthContext {
    scope: OrgScope,
    user_id: Uuid,
    session_id: Uuid,
    device_id: Option<Uuid>,
    client_id: ClientId,
    access_expires_at: OffsetDateTime,
}

impl AuthContext {
    fn new(session: AuthorizedSession) -> AuthContext {
        AuthContext {
            scope: session.scope,
            user_id: session.user_id,
            session_id: session.session_id,
            device_id: session.device_id,
            client_id: session.client_id,
            access_expires_at: session.access_expires_at,
        }
    }

    pub fn access_expires_at(&self) -> OffsetDateTime {
        self.access_expires_at
    }

    pub fn scope(&self) -> &OrgScope {
        &self.scope
    }

    pub fn user_id(&self) -> Uuid {
        self.user_id
    }

    pub fn session_id(&self) -> Uuid {
        self.session_id
    }

    pub fn device_id(&self) -> Option<Uuid> {
        self.device_id
    }

    pub fn client_id(&self) -> &ClientId {
        &self.client_id
    }
}

pub fn problem(status: StatusCode, code: &str, title: &str) -> Response {
    match serde_json::to_vec(&Problem::new(status.as_u16(), code, title)) {
        Ok(body) => (
            status,
            [(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON))],
            body,
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot encode a problem response");
            status.into_response()
        }
    }
}

fn unauthorized(challenge: &'static str, code: &str, title: &str) -> Response {
    let mut response = problem(StatusCode::UNAUTHORIZED, code, title);
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static(challenge),
    );
    response
}

pub fn missing_token() -> Response {
    unauthorized(CHALLENGE, "unauthorized", "Authentication is required")
}

pub fn invalid_token() -> Response {
    unauthorized(
        INVALID_TOKEN_CHALLENGE,
        "invalid_token",
        "The access token is invalid, expired or revoked",
    )
}

pub fn unavailable() -> Response {
    let mut response = problem(
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable",
        "The server is temporarily unavailable",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
    response
}

impl<S> FromRequestParts<S> for AuthContext
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<AuthContext, Response> {
        parts
            .extensions
            .get::<AuthContext>()
            .cloned()
            .ok_or_else(missing_token)
    }
}

enum Bearer {
    Missing,
    Malformed,
    Token(String),
}

fn is_token68(text: &str) -> bool {
    let body = text.trim_end_matches('=');
    !body.is_empty()
        && body.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/')
        })
}

fn bearer(headers: &HeaderMap) -> Bearer {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let Some(value) = values.next() else {
        return Bearer::Missing;
    };
    if values.next().is_some() {
        return Bearer::Malformed;
    }
    let Ok(text) = value.to_str() else {
        return Bearer::Malformed;
    };
    let Some((scheme, token)) = text.split_once(' ') else {
        return Bearer::Missing;
    };
    if !scheme.eq_ignore_ascii_case(BEARER) {
        return Bearer::Missing;
    }
    let token = token.trim_start_matches(' ');
    if is_token68(token) {
        Bearer::Token(token.to_owned())
    } else {
        Bearer::Malformed
    }
}

pub async fn require(
    State(tokens): State<TokenService>,
    mut request: Request,
    next: Next,
) -> Response {
    let metrics = tokens.metrics();
    let token = match bearer(request.headers()) {
        Bearer::Missing => return missing_token(),
        Bearer::Malformed => {
            metrics.rejected(ENDPOINT_API, "malformed");
            return invalid_token();
        }
        Bearer::Token(token) => token,
    };
    let session = match tokens.authorize(&token).await {
        Ok(session) => session,
        Err(AccessError::Rejected(rejection)) => {
            metrics.rejected(ENDPOINT_API, rejection.label());
            return invalid_token();
        }
        Err(AccessError::Failed(error)) => {
            metrics.rejected(ENDPOINT_API, "server");
            tracing::error!(%error, "cannot authorize an API request");
            return unavailable();
        }
    };
    let info = match client::for_client(&session.client_id, request.headers()) {
        Ok(info) => info,
        Err(error) => {
            metrics.rejected(ENDPOINT_API, "client_header");
            let title = match error {
                ClientHeaderError::Missing => "The Hail-Client header is required",
                ClientHeaderError::Invalid => "The Hail-Client header is invalid",
            };
            return problem(StatusCode::BAD_REQUEST, "invalid_request", title);
        }
    };
    if let (Some(device_id), Some(info)) = (session.device_id, info.as_ref()) {
        match tokens.touch_device(&session.scope, device_id, info).await {
            Ok(()) => {}
            Err(StoreError::NotFound) => {
                metrics.rejected(ENDPOINT_API, "device");
                return invalid_token();
            }
            Err(error) => {
                metrics.rejected(ENDPOINT_API, "server");
                tracing::error!(%error, "cannot record device activity");
                return unavailable();
            }
        }
    }
    request.extensions_mut().insert(AuthContext::new(session));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn only_a_single_bearer_credential_is_extracted() {
        assert!(matches!(bearer(&headers(&[])), Bearer::Missing));
        assert!(matches!(bearer(&headers(&["Basic YTpi"])), Bearer::Missing));
        assert!(matches!(bearer(&headers(&["Bearer"])), Bearer::Missing));
        assert!(matches!(
            bearer(&headers(&["Bearer a b"])),
            Bearer::Malformed
        ));
        assert!(matches!(
            bearer(&headers(&["Bearer a", "Bearer b"])),
            Bearer::Malformed
        ));
        assert!(
            matches!(bearer(&headers(&["bearer abc.def-ghi_"])), Bearer::Token(token) if token == "abc.def-ghi_")
        );
    }
}
