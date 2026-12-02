mod audit;
mod body;
mod limiter;
mod metrics;
mod refusal;
mod secret;

use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::response::Response;
use hail_proto::credentials::CredentialsResponse;
use hail_proto::profile::CredentialMode;
use uuid::Uuid;

use super::BodyReaders;
use crate::auth::AuthContext;
use crate::config::CredentialsConfig;
use crate::profile::{self, ProfileSettings};
use crate::secrets::{SecretRef, SecretStore};
use crate::store::assignments::{self, CredentialAccount};
use crate::tokens::TokenService;
use limiter::{Admission, CAPACITY, Limiter};
use refusal::Refusal;

pub use metrics::CredentialsMetrics;

pub const STORE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct CredentialsApi {
    limiter: Arc<Limiter>,
    metrics: Arc<CredentialsMetrics>,
}

impl CredentialsApi {
    pub fn new(config: &CredentialsConfig) -> CredentialsApi {
        CredentialsApi {
            limiter: Arc::new(Limiter::new(config, CAPACITY)),
            metrics: Arc::new(CredentialsMetrics::new()),
        }
    }

    pub fn metrics(&self) -> Arc<CredentialsMetrics> {
        self.metrics.clone()
    }
}

#[derive(Clone)]
pub(super) struct CredentialsState {
    pub(super) tokens: TokenService,
    pub(super) settings: Arc<ProfileSettings>,
    pub(super) api: CredentialsApi,
}

pub(super) async fn deliver(
    State(state): State<CredentialsState>,
    context: AuthContext,
    Extension(readers): Extension<BodyReaders>,
    secrets: Option<Extension<Arc<dyn SecretStore>>>,
    id: Result<Path<String>, PathRejection>,
    request: Request,
) -> Response {
    let secrets = secrets.map(|Extension(secrets)| secrets);
    match attempt(&state, &context, &readers, secrets.as_deref(), id, request).await {
        Ok(response) => {
            state.api.metrics.delivered();
            response
        }
        Err(refusal) => {
            state.api.metrics.refused(refusal.reason());
            if let Some((account, cause)) = refusal.denial() {
                audit::record_denial(&state, &context, account, cause).await;
            }
            refusal.response()
        }
    }
}

async fn attempt(
    state: &CredentialsState,
    context: &AuthContext,
    readers: &BodyReaders,
    secrets: Option<&dyn SecretStore>,
    id: Result<Path<String>, PathRejection>,
    request: Request,
) -> Result<Response, Refusal> {
    let device_id = match context.device_id() {
        Some(device_id) if context.client_id().has_device() => device_id,
        _ => return Err(Refusal::Console),
    };
    let admission =
        state
            .api
            .limiter
            .admit(context.session_id(), context.user_id(), Instant::now());
    if let Admission::Limit { retry_after_secs } = admission {
        return Err(Refusal::Limited { retry_after_secs });
    }
    body::empty_body(readers, request).await?;
    let account_id = account_id(id).ok_or(Refusal::NotFound {
        account: None,
        cause: "invalid_account_id",
    })?;
    let found = find_account(state, context, account_id).await?;
    if found.account.credential_mode != CredentialMode::Static {
        return Err(Refusal::Mode {
            account: account_id,
        });
    }
    let Some(reference) = found.secret_ref.as_deref() else {
        return Err(Refusal::NoCredentials {
            account: account_id,
        });
    };
    let auth_user = profile::account_usable(&state.settings, &found.account)
        .then(|| auth_user(found.account.auth_user.as_deref(), &found.account.aor))
        .flatten();
    let Some(auth_user) = auth_user else {
        tracing::warn!(%account_id, "an account cannot be used, so its credentials are not delivered");
        return Err(Refusal::Unusable {
            account: account_id,
        });
    };
    let Ok(reference) = SecretRef::from_str(reference) else {
        tracing::error!(%account_id, reason = "malformed_reference", "{}", secret::UNREADABLE_PASSWORD);
        return Err(Refusal::SecretFailed);
    };
    let Some(secrets) = secrets else {
        tracing::error!("credential delivery has no secret store");
        return Err(Refusal::Internal);
    };
    let password = secret::read_password(secrets, context, &reference, account_id).await?;
    let body = secret::encode(
        CredentialsResponse {
            account_id: account_id.to_string(),
            mode: CredentialMode::Static,
            auth_user,
            password,
            realm: None,
            expires_at: None,
        },
        account_id,
    )?;
    audit::record_delivery(state, context, device_id, account_id).await?;
    Ok(secret::respond(body))
}

async fn find_account(
    state: &CredentialsState,
    context: &AuthContext,
    account_id: Uuid,
) -> Result<CredentialAccount, Refusal> {
    let lookup = assignments::credential_account(
        state.tokens.pool(),
        context.scope(),
        context.user_id(),
        account_id,
    );
    let found = match tokio::time::timeout(STORE_TIMEOUT, lookup).await {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => return Err(Refusal::store(&error)),
        Err(_) => {
            tracing::error!(%account_id, "looking up an account for credential delivery timed out");
            return Err(Refusal::Unavailable);
        }
    };
    match found {
        None => Err(Refusal::NotFound {
            account: Some(account_id),
            cause: "account_not_found",
        }),
        Some(found) if !found.assigned => Err(Refusal::NotFound {
            account: Some(account_id),
            cause: "not_assigned",
        }),
        Some(found) => Ok(found),
    }
}

fn account_id(path: Result<Path<String>, PathRejection>) -> Option<Uuid> {
    let Path(text) = path.ok()?;
    if text.len() != uuid::fmt::Hyphenated::LENGTH {
        return None;
    }
    Uuid::try_parse(&text).ok()
}

fn auth_user(configured: Option<&str>, aor: &str) -> Option<String> {
    if let Some(name) = configured.filter(|name| !name.is_empty()) {
        return Some(name.to_owned());
    }
    let (scheme, rest) = aor.split_once(':')?;
    if !(scheme.eq_ignore_ascii_case("sip") || scheme.eq_ignore_ascii_case("sips")) {
        return None;
    }
    let (user, _) = rest.rsplit_once('@')?;
    (!user.is_empty()).then(|| user.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_auth_user_falls_back_to_the_user_part_of_the_aor() {
        assert_eq!(
            auth_user(Some("1001x"), "sip:1001@pbx.example").as_deref(),
            Some("1001x")
        );
        assert_eq!(
            auth_user(Some(""), "SIPS:a@b@pbx.example").as_deref(),
            Some("a@b")
        );
        assert_eq!(
            auth_user(None, "sip:1001@pbx.example").as_deref(),
            Some("1001")
        );
        for aor in ["sip:pbx.example", "sip:@pbx.example", "tel:1001@x", "1001"] {
            assert_eq!(auth_user(None, aor), None, "{aor}");
        }
    }

    #[test]
    fn account_ids_are_hyphenated_uuids_only() {
        let id = Uuid::now_v7();
        assert_eq!(account_id(Ok(Path(id.to_string()))), Some(id));
        for bad in [
            id.simple().to_string(),
            id.braced().to_string(),
            id.urn().to_string(),
            "x".repeat(36),
            String::new(),
        ] {
            assert_eq!(account_id(Ok(Path(bad.clone()))), None, "{bad}");
        }
    }
}
