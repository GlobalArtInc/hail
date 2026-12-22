use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::auth::{self, AuthContext, problem};
use crate::profile::{self, ProfileSettings};
use crate::store::StoreError;
use crate::tokens::TokenService;

const JSON: &str = "application/json";
const PRIVATE_NO_CACHE: &str = "private, no-cache";

#[derive(Clone)]
pub struct ProfileState {
    pub tokens: TokenService,
    pub settings: Arc<ProfileSettings>,
}

fn internal() -> Response {
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "The server failed to process the request",
    )
}

fn store_failure(error: &StoreError) -> Response {
    tracing::error!(%error, "profile request failed");
    match error {
        StoreError::Unavailable(_) => auth::unavailable(),
        _ => internal(),
    }
}

fn validators(response: &mut Response, etag: &str) -> Result<(), ()> {
    let etag = HeaderValue::from_str(etag).map_err(|_| ())?;
    let headers = response.headers_mut();
    headers.insert(header::ETAG, etag);
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(PRIVATE_NO_CACHE),
    );
    Ok(())
}

pub async fn show(
    State(state): State<ProfileState>,
    context: AuthContext,
    headers: HeaderMap,
) -> Response {
    let loaded = profile::load(
        state.tokens.pool(),
        context.scope(),
        context.user_id(),
        state.settings.avatars,
    );
    let inputs = match loaded.await {
        Ok(Some(inputs)) => inputs,
        Ok(None) => return auth::invalid_token(),
        Err(error) => return store_failure(&error),
    };
    let built = profile::assemble(&state.settings, &inputs);
    if built.profile.policy.needs_update() {
        let notes = &built.profile.policy.notes;
        tracing::warn!(
            fell_back = ?notes.fell_back_keys,
            dropped_codecs = ?notes.dropped_codecs,
            dropped_entries = ?notes.dropped_entries,
            "the merged policy has values the profile had to correct"
        );
    }
    let body = match serde_json::to_vec(&built.profile) {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(%error, "cannot encode the profile");
            return internal();
        }
    };
    let etag = profile::etag_of(&body);
    let mut response = if profile::if_none_match_hits(&headers, &etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static(JSON))],
            body,
        )
            .into_response()
    };
    if validators(&mut response, &etag).is_err() {
        tracing::error!("cannot encode the profile ETag");
        return internal();
    }
    response
}
