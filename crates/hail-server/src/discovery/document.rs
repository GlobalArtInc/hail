use hail_proto::Tolerant;
use hail_proto::discovery::{AuthMethod, Branding, DiscoveryDocument, Endpoints};
use hail_proto::error::{InvalidValue, ValidationError};

use super::source::{MethodRow, SourceError};
use super::{DiscoveryState, PluginError};

const API_VERSIONS: [u32; 1] = [1];
const AUTHORIZE_PATH: &str = "/oauth/authorize";
const TOKEN_PATH: &str = "/oauth/token";
const CHALLENGE_PATH: &str = "/oauth/challenge";
const REVOKE_PATH: &str = "/oauth/revoke";

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error(transparent)]
    Source(#[from] SourceError),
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
    let plugin = state
        .plugins
        .get(&row.kind)
        .ok_or(SkipReason::UnknownKind)?;
    let method = plugin.describe(row)?;
    let consistent =
        method.r#type == plugin.kind() && method.r#type.is_known() && method.flow.is_known();
    if consistent {
        Ok(method)
    } else {
        Err(SkipReason::Inconsistent)
    }
}

pub async fn build_document(state: &DiscoveryState) -> Result<DiscoveryDocument, BuildError> {
    let mut rows = state.source.list_enabled_ordered().await?;
    rows.retain(|row| row.enabled);
    rows.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));

    let mut auth_methods = Vec::with_capacity(rows.len());
    for row in &rows {
        match describe(state, row) {
            Ok(method) => auth_methods.push(Tolerant::Parsed(method)),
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
