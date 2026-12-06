use std::net::IpAddr;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hail_proto::auth::{
    AuthorizationCode, ChallengeRequest, ChallengeResponse, FormBody, OAuthErrorCode,
};

use super::rate_limit::{ANY_CLIENT, LimitKey};
use super::{Failure, OAuthState, UNKNOWN_CLIENT, client_failure, json_response};
use crate::i18n::{Locale, mark_localized};
use crate::signin::{ChallengeOutcome, SigninError, SigninService};
use crate::tokens::client;

pub const ENDPOINT_CHALLENGE: &str = "challenge";
const BUSY_RETRY_SECS: u64 = 1;

fn invalid_client() -> Failure {
    Failure::new(
        StatusCode::UNAUTHORIZED,
        OAuthErrorCode::InvalidClient,
        "the client is not a Hail client",
    )
}

fn invalid_session() -> Failure {
    Failure::new(
        StatusCode::BAD_REQUEST,
        OAuthErrorCode::InvalidSession,
        "the sign-in session is unknown, expired or finished; start again",
    )
}

fn access_denied() -> Failure {
    Failure::new(
        StatusCode::FORBIDDEN,
        OAuthErrorCode::AccessDenied,
        "this account is disabled; contact your administrator",
    )
}

fn busy() -> Failure {
    Failure {
        retry_after: Some(BUSY_RETRY_SECS),
        ..Failure::new(
            StatusCode::SERVICE_UNAVAILABLE,
            OAuthErrorCode::TemporarilyUnavailable,
            "the server is busy, retry shortly",
        )
    }
}

fn failed(error: &SigninError) -> Failure {
    if error.is_unavailable() {
        Failure {
            retry_after: Some(5),
            ..Failure::new(
                StatusCode::SERVICE_UNAVAILABLE,
                OAuthErrorCode::TemporarilyUnavailable,
                "the server is temporarily unavailable",
            )
        }
    } else {
        Failure::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            OAuthErrorCode::ServerError,
            "the server failed to process the request",
        )
    }
}

fn encoded(response: &ChallengeResponse) -> Response {
    match serde_json::to_vec(response) {
        Ok(body) => json_response(StatusCode::OK, body),
        Err(error) => {
            tracing::error!(%error, "cannot encode a challenge response");
            Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                OAuthErrorCode::ServerError,
                "the server failed to process the request",
            )
            .into_response()
        }
    }
}

fn localized(mut response: Response, locale: Locale) -> Response {
    mark_localized(response.headers_mut(), locale);
    response
}

pub(super) async fn challenge(State(state): State<OAuthState>, request: Request) -> Response {
    let admitted = match state.admit(request).await {
        Ok(admitted) => admitted,
        Err(limited) => return limited,
    };
    let address = admitted.address();
    let network = LimitKey::new(address, ANY_CLIENT);
    if let Some(limited) = state.limited(state.challenge_failures.admit(network, Instant::now())) {
        return limited;
    }
    let form = admitted.form;
    let parsed = form
        .as_ref()
        .ok()
        .map(|form| ChallengeRequest::from_form(form))
        .and_then(Result::ok);
    let per_client = LimitKey::new(
        address,
        parsed
            .as_ref()
            .map_or(UNKNOWN_CLIENT, |request| client::label(&request.client_id)),
    );
    if let Some(limited) = state.limited(state.failures.check(per_client, Instant::now())) {
        state.challenge_failures.release(network, Instant::now());
        return limited;
    }
    let (response, failure) = answer(
        &state,
        form.map(drop),
        parsed,
        &admitted.parts.headers,
        address,
    )
    .await;
    if failure {
        state.failures.record(per_client, Instant::now());
    } else {
        state.challenge_failures.release(network, Instant::now());
    }
    response
}

async fn answer(
    state: &OAuthState,
    form: Result<(), Failure>,
    parsed: Option<ChallengeRequest>,
    headers: &HeaderMap,
    address: Option<IpAddr>,
) -> (Response, bool) {
    let metrics = state.tokens.metrics();
    let Some(signin) = state.signin.as_ref() else {
        return (
            Failure::new(
                StatusCode::NOT_FOUND,
                OAuthErrorCode::InvalidRequest,
                "sign-in is not enabled on this server",
            )
            .into_response(),
            false,
        );
    };
    if let Err(failure) = form {
        metrics.rejected(ENDPOINT_CHALLENGE, "request");
        let counted = failure.status != StatusCode::SERVICE_UNAVAILABLE;
        return (failure.into_response(), counted);
    }
    let Some(request) = parsed else {
        metrics.rejected(ENDPOINT_CHALLENGE, "request");
        return (
            Failure::invalid_request("the request body is not a valid challenge request")
                .into_response(),
            true,
        );
    };
    if !request.client_id.is_known() {
        metrics.rejected(ENDPOINT_CHALLENGE, "client");
        abandon(signin, &request).await;
        return (invalid_client().into_response(), true);
    }
    if let Err(error) = client::for_client(&request.client_id, headers) {
        metrics.rejected(ENDPOINT_CHALLENGE, "client_header");
        abandon(signin, &request).await;
        return (client_failure(error).into_response(), true);
    }
    respond(
        signin,
        &request,
        address,
        state,
        Locale::from_headers(headers),
    )
    .await
}

async fn abandon(signin: &SigninService, request: &ChallengeRequest) {
    if let Err(error) = signin.abandon(request).await {
        tracing::warn!(%error, "cannot end the sign-in session after a refused request");
    }
}

async fn respond(
    signin: &SigninService,
    request: &ChallengeRequest,
    address: Option<IpAddr>,
    state: &OAuthState,
    locale: Locale,
) -> (Response, bool) {
    let metrics = state.tokens.metrics();
    let outcome = match signin.challenge(request, address, locale).await {
        Ok(outcome) => outcome,
        Err(error) => {
            metrics.rejected(ENDPOINT_CHALLENGE, "server");
            tracing::error!(%error, "sign-in challenge failed");
            return (failed(&error).into_response(), false);
        }
    };
    match outcome {
        ChallengeOutcome::Step { step, failed } => {
            if failed {
                metrics.rejected(ENDPOINT_CHALLENGE, "input");
            }
            (
                localized(encoded(&ChallengeResponse::Step(step)), locale),
                failed,
            )
        }
        ChallengeOutcome::Code(code) => (
            encoded(&ChallengeResponse::Code(AuthorizationCode {
                authorization_code: code,
            })),
            false,
        ),
        ChallengeOutcome::InvalidRequest(problem) => {
            metrics.rejected(ENDPOINT_CHALLENGE, problem.label());
            (
                Failure::invalid_request(problem.description()).into_response(),
                true,
            )
        }
        ChallengeOutcome::InvalidSession => {
            metrics.rejected(ENDPOINT_CHALLENGE, "session");
            (invalid_session().into_response(), true)
        }
        ChallengeOutcome::Denied => {
            metrics.rejected(ENDPOINT_CHALLENGE, "denied");
            (access_denied().into_response(), true)
        }
        ChallengeOutcome::Busy => {
            metrics.rejected(ENDPOINT_CHALLENGE, "busy");
            (busy().into_response(), false)
        }
    }
}
