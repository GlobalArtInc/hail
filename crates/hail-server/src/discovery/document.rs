use std::collections::HashSet;
use std::time::Duration;

use hail_proto::Tolerant;
use hail_proto::discovery::{AuthMethod, Branding, DiscoveryDocument, Endpoints};
use hail_proto::error::{InvalidValue, ValidationError};

use super::source::{MethodRow, SourceError};
use super::{DiscoveryState, PluginError};

const API_VERSIONS: [u32; 1] = [1];
const MAX_ID_CHARS: usize = 128;
const MAX_LABEL_CHARS: usize = 100;

pub const AUTHORIZE_PATH: &str = "/oauth/authorize";
pub const TOKEN_PATH: &str = "/oauth/token";
pub const CHALLENGE_PATH: &str = "/oauth/challenge";
pub const REVOKE_PATH: &str = "/oauth/revoke";

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("the method source did not answer within {0:?}")]
    SourceTimeout(Duration),
    #[error("invalid endpoint: {0}")]
    Endpoint(#[from] InvalidValue),
    #[error("the built document is invalid: {0}")]
    Invalid(#[from] ValidationError),
}

#[derive(Debug, thiserror::Error)]
enum SkipReason {
    #[error("no plugin for this method kind")]
    UnknownKind,
    #[error("{0}")]
    Plugin(#[from] PluginError),
    #[error("the plugin described a different method kind or an unsupported flow")]
    Inconsistent,
    #[error("the plugin described a method with a different id")]
    IdChanged,
    #[error("the method id is longer than {MAX_ID_CHARS} characters")]
    IdTooLong,
    #[error("the method label is longer than {MAX_LABEL_CHARS} characters")]
    LabelTooLong,
    #[error("another method with the same id is already listed")]
    DuplicateId,
}

fn endpoints() -> Result<Endpoints, InvalidValue> {
    Ok(Endpoints {
        authorize: AUTHORIZE_PATH.parse()?,
        token: TOKEN_PATH.parse()?,
        challenge: CHALLENGE_PATH.parse()?,
        revoke: REVOKE_PATH.parse()?,
    })
}

fn describe(state: &DiscoveryState, row: &MethodRow) -> Result<AuthMethod, SkipReason> {
    if row.id.chars().count() > MAX_ID_CHARS {
        return Err(SkipReason::IdTooLong);
    }
    if row.label.chars().count() > MAX_LABEL_CHARS {
        return Err(SkipReason::LabelTooLong);
    }
    let plugin = state
        .plugins
        .get(&row.kind)
        .ok_or(SkipReason::UnknownKind)?;
    let method = plugin.describe(row)?;
    if method.id != row.id {
        return Err(SkipReason::IdChanged);
    }
    let consistent =
        method.r#type == plugin.kind() && method.r#type.is_known() && method.flow.is_known();
    if consistent {
        Ok(method)
    } else {
        Err(SkipReason::Inconsistent)
    }
}

pub async fn build_document(state: &DiscoveryState) -> Result<DiscoveryDocument, BuildError> {
    let timeout = state.timing.source_timeout;
    let mut rows = tokio::time::timeout(timeout, state.source.list_enabled_ordered())
        .await
        .map_err(|_| BuildError::SourceTimeout(timeout))??;
    rows.retain(|row| row.enabled);
    rows.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));

    let mut auth_methods = Vec::with_capacity(rows.len());
    let mut listed = HashSet::new();
    for row in &rows {
        let described = if listed.contains(&row.id) {
            Err(SkipReason::DuplicateId)
        } else {
            describe(state, row)
        };
        match described {
            Ok(method) => {
                listed.insert(row.id.clone());
                auth_methods.push(Tolerant::Parsed(method));
            }
            Err(reason) => tracing::warn!(
                method_id = %row.id,
                kind = %row.kind,
                %reason,
                "skipping an authentication method in the discovery document"
            ),
        }
    }

    let config = &state.config;
    let document = DiscoveryDocument {
        issuer: config.issuer.clone(),
        name: config.name.clone(),
        api: API_VERSIONS.to_vec(),
        min_client_version: config.min_client_version.clone(),
        dev_mode: state.dev_mode.0,
        auth_methods,
        endpoints: endpoints()?,
        branding: config.logo.clone().map(|logo| Branding {
            logo: Some(logo),
            accent: None,
        }),
        dpop_signing_alg_values_supported: None,
    };
    document.validate()?;
    Ok(document)
}
