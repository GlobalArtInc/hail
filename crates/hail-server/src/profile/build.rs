use hail_proto::capabilities::Capability;
use hail_proto::discovery::Branding;
use hail_proto::profile::{
    Account, CredentialMode, DirectorySettings, Edge, ManualAccounts, NatMode, Organisation,
    Profile, ProfileUser, PushSettings, SipServer, UpdateSettings, VoicemailSettings,
};
use hail_proto::tolerant::{NeedsUpdate, Tolerant, UpdateReason};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::DiscoveryConfig;
use crate::store::assignments::{self, ProfileAccountRow};
use crate::store::avatars::{self, Sources};
use crate::store::policies::{self, LayeredPolicy, PolicyScope};
use crate::store::users::{self, UserStatus};
use crate::store::{OrgScope, StoreError, organisations};

use super::merge::{GroupLayer, MergedPolicy, OverrideAttempt, PolicyLayer, PolicyLayers, merge};

pub const SCHEMA_VERSION: u32 = 1;

const UPDATE_CHANNEL: &str = "stable";
const SNAPSHOT: &str = "begin isolation level repeatable read read only";

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileSettings {
    pub branding: Option<Branding>,
    pub update: UpdateSettings,
    pub directory_enabled: bool,
    pub voicemail_enabled: bool,
    pub edge_uri: Option<String>,
    pub push_enabled: bool,
    pub avatars: Sources,
}

impl ProfileSettings {
    pub fn from_discovery(config: &DiscoveryConfig) -> ProfileSettings {
        ProfileSettings {
            branding: config.logo.clone().map(|logo| Branding {
                logo: Some(logo),
                accent: None,
            }),
            update: UpdateSettings {
                channel: UPDATE_CHANNEL.to_owned(),
                min_version: Some(config.min_client_version.clone()),
                max_version: None,
            },
            directory_enabled: false,
            voicemail_enabled: true,
            edge_uri: None,
            push_enabled: config.direct_push,
            avatars: Sources::for_apps(config.gravatar),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileInputs {
    pub organisation_name: String,
    pub user: ProfileUser,
    pub layers: PolicyLayers,
    pub accounts: Vec<ProfileAccountRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuiltProfile {
    pub profile: Profile,
    pub overridden_attempts: Vec<OverrideAttempt>,
    pub unusable_accounts: Vec<Uuid>,
}

pub async fn load(
    pool: &PgPool,
    scope: &OrgScope,
    user_id: Uuid,
    sources: Sources,
) -> Result<Option<ProfileInputs>, StoreError> {
    let mut tx = pool.begin_with(SNAPSHOT).await?;
    let Some(user) = users::find_by_id(&mut *tx, scope, user_id)
        .await?
        .filter(|user| user.status == UserStatus::Active)
    else {
        return Ok(None);
    };
    let organisation = organisations::get(&mut *tx, scope).await?;
    let stored = policies::layers_for_user(&mut *tx, scope, user_id).await?;
    let accounts = assignments::profile_accounts_for_user(&mut *tx, scope, user_id).await?;
    let avatar = avatars::token(&mut *tx, scope, user_id, sources).await?;
    tx.commit().await?;

    Ok(Some(ProfileInputs {
        organisation_name: organisation.name,
        user: ProfileUser {
            display_name: user.display_name.unwrap_or_default(),
            email: user.email,
            id: Some(user.id.to_string()),
            avatar,
        },
        layers: layers_from(stored)?,
        accounts,
    }))
}

pub fn layers_from(stored: Vec<LayeredPolicy>) -> Result<PolicyLayers, StoreError> {
    let mut layers = PolicyLayers::default();
    for entry in stored {
        let layer = PolicyLayer {
            settings: entry.policy.settings,
            locked_keys: entry.policy.locked_keys,
        };
        match (entry.policy.scope, entry.group_name) {
            (PolicyScope::Org, _) => layers.org = Some(layer),
            (PolicyScope::User(_), _) => layers.user = Some(layer),
            (PolicyScope::Group(id), Some(name)) => {
                layers.groups.push(GroupLayer { id, name, layer })
            }
            (PolicyScope::Group(_), None) => return Err(StoreError::Malformed("group_name")),
        }
    }
    Ok(layers)
}

#[derive(Debug, thiserror::Error)]
enum Unusable {
    #[error("the SIP server settings cannot be expressed in the profile")]
    ServerSettings,
    #[error("the account uses the edge but no edge endpoint is configured")]
    EdgeNotConfigured(Box<Account>),
}

fn sip_server(row: &ProfileAccountRow) -> Result<SipServer, Unusable> {
    let Value::Object(mut fields) = row.server.settings.clone() else {
        return Err(Unusable::ServerSettings);
    };
    fields.insert("id".to_owned(), Value::String(row.server.id.to_string()));
    fields.insert(
        "domain".to_owned(),
        Value::String(row.server.domain.clone()),
    );
    fields.remove("label");
    fields.remove("port");
    if let Some(label) = &row.server.label {
        fields.insert("label".to_owned(), Value::String(label.clone()));
    }
    if let Some(port) = row.server.port {
        fields.insert("port".to_owned(), Value::from(port));
    }
    serde_json::from_value(Value::Object(fields)).map_err(|_| Unusable::ServerSettings)
}

fn account(row: &ProfileAccountRow, settings: &ProfileSettings) -> Result<Account, Unusable> {
    let sip_server = sip_server(row)?;
    let mut requires = Vec::new();
    let mut edge = None;
    if row.credential_mode == CredentialMode::Edge {
        requires.push(Capability::Edge);
        edge = settings.edge_uri.clone().map(|uri| Edge { uri });
    }
    if sip_server.nat.mode == NatMode::Ice {
        requires.push(Capability::Ice);
    }
    let account = Account {
        id: row.id.to_string(),
        aor: row.aor.clone(),
        auth_user: row.auth_user.clone(),
        display_name: row.display_name.clone(),
        call_display: row.call_display.clone(),
        credential_mode: row.credential_mode,
        requires,
        edge,
        unique_user_per_registration: row.unique_user_per_registration,
        sip_server,
    };
    if account.credential_mode == CredentialMode::Edge && account.edge.is_none() {
        return Err(Unusable::EdgeNotConfigured(Box::new(account)));
    }
    Ok(account)
}

fn needs_update(row: &ProfileAccountRow, reason: Unusable) -> Tolerant<Account> {
    let id = row.id.to_string();
    let label = row
        .server
        .label
        .clone()
        .unwrap_or_else(|| row.server.domain.clone());
    let stub = json!({"id": id, "label": label});
    let (update_reason, raw) = match reason {
        Unusable::ServerSettings => (UpdateReason::InvalidField { path: "aor" }, stub),
        Unusable::EdgeNotConfigured(account) => {
            let raw = serde_json::to_value(account.as_ref()).unwrap_or_else(|error| {
                tracing::error!(%error, "cannot encode an edge account");
                stub
            });
            (UpdateReason::EdgeMismatch, raw)
        }
    };
    Tolerant::NeedsUpdate(NeedsUpdate {
        id: Some(id),
        label: Some(label),
        reason: update_reason,
        raw,
    })
}

pub fn account_usable(settings: &ProfileSettings, row: &ProfileAccountRow) -> bool {
    account(row, settings).is_ok()
}

pub fn assemble(settings: &ProfileSettings, inputs: &ProfileInputs) -> BuiltProfile {
    let MergedPolicy {
        mut policy,
        overridden_attempts,
        ..
    } = merge(&inputs.layers);
    policy.manual_accounts.get_or_insert(ManualAccounts::Allow);

    let mut accounts = Vec::with_capacity(inputs.accounts.len());
    let mut unusable_accounts = Vec::new();
    for row in &inputs.accounts {
        match account(row, settings) {
            Ok(account) => accounts.push(Tolerant::Parsed(account)),
            Err(reason) => {
                tracing::warn!(
                    account_id = %row.id,
                    server_id = %row.server.id,
                    %reason,
                    "delivering an account as needing an update"
                );
                unusable_accounts.push(row.id);
                accounts.push(needs_update(row, reason));
            }
        }
    }
    for attempt in &overridden_attempts {
        tracing::debug!(
            key = %attempt.key,
            layer = %attempt.source,
            "a policy layer tried to override a locked key"
        );
    }
    for account_id in &unusable_accounts {
        tracing::debug!(%account_id, "account delivered as needing an update");
    }

    let profile = Profile {
        schema_version: SCHEMA_VERSION,
        organisation: Organisation {
            name: inputs.organisation_name.clone(),
            branding: settings.branding.clone(),
        },
        policy,
        accounts,
        directory: Some(DirectorySettings {
            enabled: settings.directory_enabled,
        }),
        voicemail: Some(VoicemailSettings {
            enabled: settings.voicemail_enabled,
        }),
        update: Some(settings.update.clone()),
        push: settings.push_enabled.then_some(PushSettings {
            enabled: true,
            server_id: None,
        }),
        user: Some(inputs.user.clone()),
    };
    BuiltProfile {
        profile,
        overridden_attempts,
        unusable_accounts,
    }
}
