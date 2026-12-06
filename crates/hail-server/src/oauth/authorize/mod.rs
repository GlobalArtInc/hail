mod deliver;
mod origin;
mod page;
mod params;
mod redirect;
mod words;

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router, middleware};
use hail_proto::auth::ClientId;

use super::rate_limit::{ANY_CLIENT, Decision, LimitKey};
use super::{Failure, OAuthState, UNKNOWN_CLIENT, read_form};
use crate::discovery::AUTHORIZE_PATH;
use crate::i18n::Locale;
use crate::signin::{HostedOutcome, HostedRequest, HostedStart, SigninService};
use crate::tokens::client;
use crate::tokens::codes::is_s256_challenge;
use page::Notice;
use params::Params;
use redirect::Back;

pub use page::escape;
pub use redirect::{
    CONSOLE_CALLBACK_PATH, DESKTOP_CALLBACK_PATH, IOS_REDIRECT_URI, console_redirect_uri,
};

pub const ENDPOINT_AUTHORIZE: &str = "authorize";
const INVALID_REQUEST: &str = "invalid_request";
const ACCESS_DENIED: &str = "access_denied";
const UNSUPPORTED_RESPONSE_TYPE: &str = "unsupported_response_type";

pub(super) fn routes(signin: SigninService) -> Router<OAuthState> {
    Router::new()
        .route(AUTHORIZE_PATH, get(show).head(peek).post(submit))
        .layer(Extension(signin))
        .layer(middleware::map_response(page::secure))
}

async fn peek() -> Response {
    page::empty()
}

fn limited(state: &OAuthState, decision: Decision, locale: Locale) -> Option<Response> {
    let Decision::Limit { retry_after_secs } = decision else {
        return None;
    };
    state.tokens.metrics().rate_limited();
    Some(page::notice(Notice::TooMany(retry_after_secs), locale))
}

fn gate(state: &OAuthState, address: Option<IpAddr>, locale: Locale) -> Result<LimitKey, Response> {
    let now = Instant::now();
    let network = LimitKey::new(address, ANY_CLIENT);
    let refused = limited(state, state.requests.admit(network, now), locale)
        .or_else(|| {
            limited(
                state,
                state
                    .failures
                    .check(LimitKey::new(address, UNKNOWN_CLIENT), now),
                locale,
            )
        })
        .or_else(|| limited(state, state.challenge_failures.admit(network, now), locale));
    match refused {
        Some(response) => Err(response),
        None => Ok(network),
    }
}

async fn guarded<F>(
    state: &OAuthState,
    network: LimitKey,
    per_client: LimitKey,
    locale: Locale,
    work: F,
) -> Response
where
    F: Future<Output = (Response, bool)>,
{
    if let Some(response) = limited(
        state,
        state.failures.check(per_client, Instant::now()),
        locale,
    ) {
        state.challenge_failures.release(network, Instant::now());
        return response;
    }
    let (response, failed) = work.await;
    if failed {
        state.failures.record(per_client, Instant::now());
    } else {
        state.challenge_failures.release(network, Instant::now());
    }
    response
}

fn client_key(address: Option<IpAddr>, client_id: Option<&ClientId>) -> LimitKey {
    LimitKey::new(address, client_id.map_or(UNKNOWN_CLIENT, client::label))
}

fn sent(response: Option<Response>, locale: Locale) -> Response {
    response.unwrap_or_else(|| page::notice(Notice::Failed, locale))
}

async fn show(
    State(state): State<OAuthState>,
    Extension(signin): Extension<SigninService>,
    request: Request,
) -> Response {
    let address = state.client_ip(&request);
    let locale = Locale::from_headers(request.headers());
    let network = match gate(&state, address, locale) {
        Ok(network) => network,
        Err(response) => return response,
    };
    let params = Params::parse(request.uri().query().unwrap_or_default());
    let client_id = params.one("client_id").ok().flatten().map(ClientId::from);
    let per_client = client_key(address, client_id.as_ref());
    guarded(
        &state,
        network,
        per_client,
        locale,
        start(&state, &signin, &params, client_id, locale),
    )
    .await
}

async fn start(
    state: &OAuthState,
    signin: &SigninService,
    params: &Params,
    client_id: Option<ClientId>,
    locale: Locale,
) -> (Response, bool) {
    let metrics = state.tokens.metrics();
    let issuer = state.tokens.settings().issuer.as_str();
    let (Some(client_id), Ok(Some(uri))) = (client_id, params.one("redirect_uri")) else {
        metrics.rejected(ENDPOINT_AUTHORIZE, "request");
        return (page::notice(Notice::InvalidLink, locale), true);
    };
    let Some(redirect) = redirect::registered(&client_id, uri, issuer) else {
        metrics.rejected(ENDPOINT_AUTHORIZE, "redirect_uri");
        return (page::notice(Notice::UnknownApp, locale), true);
    };
    let oauth_state = params
        .one("state")
        .ok()
        .flatten()
        .filter(|value| redirect::is_state(value));
    let back = Back {
        redirect: &redirect,
        state: oauth_state,
        issuer,
        status: StatusCode::FOUND,
    };
    let refuse = |reason: &'static str, error: &str, description: &str| {
        metrics.rejected(ENDPOINT_AUTHORIZE, reason);
        (sent(back.error(error, description), locale), true)
    };
    let Some(oauth_state) = oauth_state else {
        return refuse(
            "state",
            INVALID_REQUEST,
            "state is required and must be at most 512 visible ASCII characters",
        );
    };
    if params.any_repeated() {
        return refuse("request", INVALID_REQUEST, "a parameter is repeated");
    }
    match params.one("response_type") {
        Ok(Some("code")) => {}
        Ok(Some(_)) => {
            return refuse(
                "response_type",
                UNSUPPORTED_RESPONSE_TYPE,
                "only response_type=code is supported",
            );
        }
        _ => {
            return refuse(
                "response_type",
                INVALID_REQUEST,
                "response_type is required",
            );
        }
    }
    let challenge = params.one("code_challenge").ok().flatten();
    let pkce = params.one("code_challenge_method") == Ok(Some("S256"))
        && challenge.is_some_and(is_s256_challenge);
    let (true, Some(code_challenge)) = (pkce, challenge) else {
        return refuse(
            "code_challenge",
            INVALID_REQUEST,
            "a base64url SHA-256 code_challenge with code_challenge_method=S256 is required",
        );
    };
    let Ok(Some(method)) = params.one("method") else {
        return refuse("method", INVALID_REQUEST, "method is required");
    };
    let request = HostedRequest {
        client_id: &client_id,
        method,
        code_challenge,
        device_id: params.one("device_id").ok().flatten(),
        redirect_uri: &redirect.uri,
        state: oauth_state,
    };
    match signin.begin_hosted(&request).await {
        Ok(HostedStart::Form(form)) => (
            page::form(
                &client_id,
                &form,
                &BTreeMap::new(),
                &redirect.form_action,
                locale,
            ),
            false,
        ),
        Ok(HostedStart::Refused(problem)) => {
            refuse(problem.label(), INVALID_REQUEST, problem.description())
        }
        Err(error) => deliver::failed(state, &back, &error, locale),
    }
}

fn body_notice(failure: &Failure) -> Notice {
    match failure.status {
        StatusCode::SERVICE_UNAVAILABLE => Notice::Busy,
        StatusCode::REQUEST_TIMEOUT => Notice::Timeout,
        _ => Notice::InvalidLink,
    }
}

async fn submit(
    State(state): State<OAuthState>,
    Extension(signin): Extension<SigninService>,
    request: Request,
) -> Response {
    let address = state.client_ip(&request);
    let locale = Locale::from_headers(request.headers());
    let network = match gate(&state, address, locale) {
        Ok(network) => network,
        Err(response) => return response,
    };
    let (parts, body) = request.into_parts();
    let form = read_form(&state.body_readers, &parts.headers, body).await;
    let fields = form.as_deref().ok().map(|text| Params::parse(text));
    let client_id = fields
        .as_ref()
        .and_then(|fields| fields.one("client_id").ok().flatten())
        .map(ClientId::from);
    let per_client = client_key(address, client_id.as_ref());
    let work = answer(
        &state,
        &signin,
        form.map(drop),
        fields,
        client_id,
        &parts.headers,
        address,
    );
    guarded(&state, network, per_client, locale, work).await
}

async fn answer(
    state: &OAuthState,
    signin: &SigninService,
    form: Result<(), Failure>,
    fields: Option<Params>,
    client_id: Option<ClientId>,
    headers: &HeaderMap,
    address: Option<IpAddr>,
) -> (Response, bool) {
    let metrics = state.tokens.metrics();
    let locale = Locale::from_headers(headers);
    if let Err(failure) = form {
        metrics.rejected(ENDPOINT_AUTHORIZE, "request");
        let counted = failure.status != StatusCode::SERVICE_UNAVAILABLE;
        return (page::notice(body_notice(&failure), locale), counted);
    }
    if origin::cross_site(headers, &state.tokens.settings().issuer) {
        metrics.rejected(ENDPOINT_AUTHORIZE, "origin");
        return (page::notice(Notice::Resubmitted, locale), true);
    }
    let Some(mut fields) = fields.filter(|fields| !fields.any_repeated()) else {
        metrics.rejected(ENDPOINT_AUTHORIZE, "request");
        return (page::notice(Notice::InvalidLink, locale), true);
    };
    let session = fields.take("auth_session");
    let csrf = fields.take("csrf_token");
    fields.take("client_id");
    let inputs = fields.into_inputs();
    let (Some(client_id), Some(session)) = (client_id.filter(ClientId::is_known), session) else {
        metrics.rejected(ENDPOINT_AUTHORIZE, "session");
        return (page::notice(Notice::Expired, locale), true);
    };
    let outcome = signin
        .continue_hosted(&client_id, &session, csrf.as_ref(), &inputs, address)
        .await;
    match outcome {
        Ok(HostedOutcome::UnknownSession) => {
            metrics.rejected(ENDPOINT_AUTHORIZE, "session");
            (page::notice(Notice::Expired, locale), true)
        }
        Ok(HostedOutcome::Forged) => {
            metrics.rejected(ENDPOINT_AUTHORIZE, "csrf");
            (page::notice(Notice::Resubmitted, locale), true)
        }
        Ok(HostedOutcome::Answered { target, answer }) => {
            deliver::deliver(state, &target, answer, &inputs, locale)
        }
        Err(error) => {
            metrics.rejected(ENDPOINT_AUTHORIZE, "server");
            tracing::error!(%error, "browser sign-in step failed");
            let notice = if error.is_unavailable() {
                Notice::Unavailable
            } else {
                Notice::Failed
            };
            (page::notice(notice, locale), false)
        }
    }
}
