use std::collections::BTreeMap;

use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::Secret;

use super::page::{self, Notice};
use super::redirect::{self, Back};
use super::{ACCESS_DENIED, ENDPOINT_AUTHORIZE, INVALID_REQUEST, sent};
use crate::i18n::Locale;
use crate::oauth::OAuthState;
use crate::signin::{HostedAnswer, HostedTarget, Refusal, SigninError};

const SERVER_ERROR: &str = "server_error";
const TEMPORARILY_UNAVAILABLE: &str = "temporarily_unavailable";

pub fn failed(
    state: &OAuthState,
    back: &Back<'_>,
    error: &SigninError,
    locale: Locale,
) -> (Response, bool) {
    state
        .tokens
        .metrics()
        .rejected(ENDPOINT_AUTHORIZE, "server");
    tracing::error!(%error, "browser sign-in failed");
    let response = if error.is_unavailable() {
        back.error(
            TEMPORARILY_UNAVAILABLE,
            "the server is busy; start signing in again in a moment",
        )
    } else {
        back.error(
            SERVER_ERROR,
            "the server could not complete the sign-in; start again later",
        )
    };
    (sent(response, locale), false)
}

pub fn deliver(
    state: &OAuthState,
    target: &HostedTarget,
    answer: HostedAnswer,
    inputs: &BTreeMap<String, Secret>,
    locale: Locale,
) -> (Response, bool) {
    let metrics = state.tokens.metrics();
    let issuer = state.tokens.settings().issuer.as_str();
    let Some(redirect) = redirect::registered(&target.client_id, &target.redirect_uri, issuer)
    else {
        metrics.rejected(ENDPOINT_AUTHORIZE, "redirect_uri");
        return (page::notice(Notice::UnknownApp, locale), true);
    };
    let back = Back {
        redirect: &redirect,
        state: Some(&target.state),
        issuer,
        status: StatusCode::SEE_OTHER,
    };
    let client_id = &target.client_id;
    let refuse = |reason: &'static str, error: &str, description: &str| {
        metrics.rejected(ENDPOINT_AUTHORIZE, reason);
        (sent(back.error(error, description), locale), true)
    };
    match answer {
        HostedAnswer::Form { form, failed } => {
            if failed {
                metrics.rejected(ENDPOINT_AUTHORIZE, "input");
            }
            (
                page::form(client_id, &form, inputs, &redirect.form_action, locale),
                failed,
            )
        }
        HostedAnswer::Busy(form) => {
            metrics.rejected(ENDPOINT_AUTHORIZE, "busy");
            (
                page::busy(client_id, &form, inputs, &redirect.form_action, locale),
                false,
            )
        }
        HostedAnswer::Code(code) => (sent(back.code(&code), locale), false),
        HostedAnswer::Refused(Refusal::Denied) => refuse(
            "denied",
            ACCESS_DENIED,
            "this account is disabled; contact your administrator",
        ),
        HostedAnswer::Refused(Refusal::Ended) => refuse(
            "session",
            ACCESS_DENIED,
            "the sign-in session ended; start again",
        ),
        HostedAnswer::Refused(Refusal::Problem(problem)) => {
            refuse(problem.label(), INVALID_REQUEST, problem.description())
        }
        HostedAnswer::Failed(error) => failed(state, &back, &error, locale),
    }
}
