use hail_proto::capabilities::Capability;
use hail_proto::discovery::Branding;
use hail_proto::profile::{
    Account, CredentialMode, DirectorySettings, Edge, ManualAccounts, NatMode, Organisation,
    Profile, SipServer, UpdateSettings, VoicemailSettings,
};
use hail_proto::tolerant::{Tolerant, Validate};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::DiscoveryConfig;
use crate::store::assignments::{self, ProfileAccountRow};
use crate::store::policies::{self, PolicyScope};
use crate::store::users::{self, UserStatus};
use crate::store::{OrgScope, StoreError, organisations};

use super::merge::{GroupLayer, OverrideAttempt, PolicyLayer, PolicyLayers, merge};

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
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileInputs {
    pub organisation_name: String,
    pub layers: PolicyLayers,
    pub accounts: Vec<ProfileAccountRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuiltProfile {
    pub profile: Profile,
    pub overridden_attempts: Vec<OverrideAttempt>,
    pub skipped_accounts: Vec<Uuid>,
}

pub async fn load(
    pool: &PgPool,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<ProfileInputs>, StoreError> {
    let mut tx = pool.begin_with(SNAPSHOT).await?;
    let active = users::find_by_id(&mut *tx, scope, user_id)
        .await?
        .is_some_and(|user| user.status == UserStatus::Active);
    if !active {
        return Ok(None);
    }
    let organisation = organisations::get(&mut *tx, scope).await?;
    let stored = policies::layers_for_user(&mut *tx, scope, user_id).await?;
    let accounts = assignments::profile_accounts_for_user(&mut *tx, scope, user_id).await?;
    tx.commit().await?;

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
    Ok(Some(ProfileInputs {
        organisation_name: organisation.name,
        layers,
        accounts,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum SkipReason {
    #[error("the SIP server settings cannot be expressed in the profile")]
    ServerSettings,
    #[error("the account uses the edge but no edge endpoint is configured")]
    EdgeNotConfigured,
    #[error("the account fails the profile rules")]
    Invalid,
}

fn sip_server(row: &ProfileAccountRow) -> Result<SipServer, SkipReason> {
    let Value::Object(mut fields) = row.server.settings.clone() else {
        return Err(SkipReason::ServerSettings);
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
    serde_json::from_value(Value::Object(fields)).map_err(|_| SkipReason::ServerSettings)
}

fn account(row: &ProfileAccountRow, settings: &ProfileSettings) -> Result<Account, SkipReason> {
    let sip_server = sip_server(row)?;
    let mut requires = Vec::new();
    let edge = match row.credential_mode {
        CredentialMode::Edge => {
            let uri = settings
                .edge_uri
                .clone()
                .ok_or(SkipReason::EdgeNotConfigured)?;
            requires.push(Capability::Edge);
            Some(Edge { uri })
        }
        CredentialMode::Static | CredentialMode::Ephemeral => None,
    };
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
    account.validate().map_err(|_| SkipReason::Invalid)?;
    Ok(account)
}

pub fn assemble(settings: &ProfileSettings, inputs: &ProfileInputs) -> BuiltProfile {
    let merged = merge(&inputs.layers);
    let mut policy = merged.policy;
    policy.manual_accounts.get_or_insert(ManualAccounts::Allow);

    let mut accounts = Vec::with_capacity(inputs.accounts.len());
    let mut skipped_accounts = Vec::new();
    for row in &inputs.accounts {
        match account(row, settings) {
            Ok(account) => accounts.push(Tolerant::Parsed(account)),
            Err(reason) => {
                tracing::warn!(
                    account_id = %row.id,
                    server_id = %row.server.id,
                    %reason,
                    "skipping an account in the profile"
                );
                skipped_accounts.push(row.id);
            }
        }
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
        push: None,
    };
    BuiltProfile {
        profile,
        overridden_attempts: merged.overridden_attempts,
        skipped_accounts,
    }
}
