use axum::extract::{Request, State};
use axum::http::header::InvalidHeaderValue;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use subtle::ConstantTimeEq;
use url::form_urlencoded;

use super::cookie::{self, Lookup, SIGN_IN_COOKIE_NAME, SIGN_IN_LIFETIME, SameSite};
use super::problem::{Problem, RequestId};
use super::{AdminState, CONSOLE_HOME};
use crate::discovery::AUTHORIZE_PATH;
use crate::store::auth_methods::DEFAULT_METHOD_ID;
use crate::tokens::GrantError;
use crate::tokens::codes::s256_challenge;
use crate::tokens::{console_secret_hash, random_secret};

const SEPARATOR: char = '.';

struct Pending {
    state: Secret,
    verifier: Secret,
}

fn authorize_location(state: &AdminState, pending: &Pending) -> String {
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("response_type", "code")
        .append_pair("client_id", ClientId::Console.as_str())
        .append_pair("method", DEFAULT_METHOD_ID)
        .append_pair("redirect_uri", &state.callback_url)
        .append_pair("state", pending.state.expose())
        .append_pair("code_challenge", &s256_challenge(pending.verifier.expose()))
        .append_pair("code_challenge_method", "S256")
        .finish();
    format!("{AUTHORIZE_PATH}?{query}")
}

fn redirect(
    location: &str,
    cookies: Vec<Result<HeaderValue, InvalidHeaderValue>>,
) -> Option<Response> {
    let mut response = StatusCode::SEE_OTHER.into_response();
    let headers = response.headers_mut();
    headers.insert(header::LOCATION, HeaderValue::try_from(location).ok()?);
    for value in cookies {
        headers.append(header::SET_COOKIE, value.ok()?);
    }
    Some(response)
}

pub async fn start(State(state): State<AdminState>, request_id: RequestId) -> Response {
    let pending = match (random_secret(), random_secret()) {
        (Ok(state), Ok(verifier)) => Pending { state, verifier },
        _ => {
            tracing::error!(%request_id, "the system random number generator failed");
            return Problem::internal().respond(request_id);
        }
    };
    let stored = Secret::new(format!(
        "{}{SEPARATOR}{}",
        pending.state.expose(),
        pending.verifier.expose()
    ));
    let cookies = vec![cookie::set(
        SIGN_IN_COOKIE_NAME,
        stored.expose(),
        SIGN_IN_LIFETIME,
        SameSite::Lax,
    )];
    redirect(&authorize_location(&state, &pending), cookies).unwrap_or_else(|| {
        tracing::error!(%request_id, "cannot build the console sign-in redirect");
        Problem::internal().respond(request_id)
    })
}

fn pending(headers: &HeaderMap) -> Option<Pending> {
    let Lookup::Found(stored) = cookie::find(headers, SIGN_IN_COOKIE_NAME) else {
        return None;
    };
    let stored = Secret::new(stored);
    let (state, verifier) = stored.expose().split_once(SEPARATOR)?;
    if console_secret_hash(state).is_none() || console_secret_hash(verifier).is_none() {
        return None;
    }
    Some(Pending {
        state: Secret::new(state),
        verifier: Secret::new(verifier),
    })
}

struct Callback {
    code: Secret,
    state: Secret,
}

fn callback(query: Option<&str>) -> Option<Callback> {
    let mut code = None;
    let mut state = None;
    for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let slot = match name.as_ref() {
            "code" => &mut code,
            "state" => &mut state,
            "error" => return None,
            _ => continue,
        };
        if slot.replace(Secret::new(value.into_owned())).is_some() {
            return None;
        }
    }
    Some(Callback {
        code: code?,
        state: state?,
    })
}

fn failed(request_id: RequestId, problem: Problem<'_>) -> Response {
    let mut response = problem.respond(request_id);
    match cookie::clear(SIGN_IN_COOKIE_NAME, SameSite::Lax) {
        Ok(cleared) => {
            response.headers_mut().append(header::SET_COOKIE, cleared);
        }
        Err(error) => {
            tracing::error!(%error, %request_id, "cannot build the cookie that ends a console sign-in");
        }
    }
    response
}

pub async fn refuse_head() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, HeaderValue::from_static("GET"))],
    )
        .into_response()
}

pub async fn finish(
    State(state): State<AdminState>,
    request_id: RequestId,
    request: Request,
) -> Response {
    let pending = pending(request.headers());
    let callback = callback(request.uri().query());
    let (Some(pending), Some(callback)) = (pending, callback) else {
        tracing::debug!(%request_id, "console sign-in callback without a matching sign-in");
        return failed(request_id, Problem::sign_in_failed());
    };
    let state_matches: bool = callback
        .state
        .expose()
        .as_bytes()
        .ct_eq(pending.state.expose().as_bytes())
        .into();
    if !state_matches {
        tracing::debug!(%request_id, "console sign-in callback with a foreign state");
        return failed(request_id, Problem::sign_in_failed());
    }
    let opened = state
        .tokens
        .open_console_session(
            &callback.code,
            &pending.verifier,
            &state.callback_url,
            state.settings.session_lifetime(),
        )
        .await;
    let signed_in = match opened {
        Ok(signed_in) => signed_in,
        Err(GrantError::Rejected(reason)) => {
            tracing::info!(%request_id, reason, "console sign-in code rejected");
            return failed(request_id, Problem::sign_in_failed());
        }
        Err(GrantError::MissingClientInfo) => return failed(request_id, Problem::sign_in_failed()),
        Err(GrantError::Failed(error)) => {
            tracing::error!(%request_id, %error, "cannot open a console session");
            return Problem::token(&error).respond(request_id);
        }
    };
    let cookies = vec![
        cookie::set(
            state.settings.cookie_name(),
            signed_in.secret.expose(),
            state.settings.session_lifetime(),
            SameSite::Strict,
        ),
        cookie::clear(SIGN_IN_COOKIE_NAME, SameSite::Lax),
    ];
    tracing::info!(%request_id, session_id = %signed_in.session_id, "console session opened");
    redirect(CONSOLE_HOME, cookies).unwrap_or_else(|| {
        tracing::error!(%request_id, "cannot build the console session cookie");
        Problem::internal().respond(request_id)
    })
}
