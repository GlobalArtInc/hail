use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use hail_proto::profile::CredentialMode;
use hail_push::{
    ApnsConfig, ApnsHandle, ApnsSender, CallWake, Delivered, Endpoints, ProviderKey, Push,
    PushError, PushSender,
};
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::{Config, PushConfig};
use crate::db;
use crate::store::assignments::{self, ProfileAccountRow};
use crate::store::audit::{self, NewAuditEvent};
use crate::store::devices::{self, Device, DeviceStatus};
use crate::store::{OrgScope, StoreError};

pub const PUSH_SENT: &str = "push_sent";
pub const PUSH_FAILED: &str = "push_failed";
const CLI_ACTOR: &str = "cli";

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("push: {0}")]
    Key(#[from] hail_push::KeyError),
    #[error("push: {0}")]
    Sender(#[from] hail_push::SetupError),
}

pub fn sender(config: &PushConfig) -> Result<Option<Arc<ApnsSender>>, SetupError> {
    let PushConfig::Direct(direct) = config else {
        return Ok(None);
    };
    let key = ProviderKey::load(&direct.key_file, &direct.key_id, &direct.team_id)?;
    let mut apns = ApnsConfig::new(&direct.topic);
    if let Some(base) = &direct.base_url {
        apns.endpoints = Endpoints::single(base)?;
        tracing::warn!(
            base_url = %base,
            "push.base_url is set: pushes go to this address instead of Apple; use it only for tests"
        );
    }
    Ok(Some(Arc::new(ApnsSender::new(key, apns)?)))
}

#[derive(Debug)]
pub enum Delivery {
    Sent(Delivered),
    Failed { error: PushError, cleared: bool },
}

#[derive(Debug, thiserror::Error)]
pub enum DeliverError {
    #[error("the device is revoked")]
    Revoked,
    #[error("the device has no APNs push registration")]
    NoHandle,
    #[error("the push outcome could not be recorded: {0}")]
    Store(#[from] StoreError),
}

fn push_details(push: &Push, handle: &ApnsHandle) -> Map<String, Value> {
    let mut details = Map::new();
    details.insert("kind".to_owned(), json!(push.kind()));
    details.insert(
        "environment".to_owned(),
        json!(handle.environment().as_str()),
    );
    if let Push::Call(call) = push {
        details.insert("account_id".to_owned(), json!(call.account_id.to_string()));
        details.insert("wake_id".to_owned(), json!(call.wake_id.to_string()));
    }
    details
}

pub async fn deliver(
    pool: &PgPool,
    scope: &OrgScope,
    device: &Device,
    push: &Push,
    sender: &dyn PushSender,
    actor: &str,
) -> Result<Delivery, DeliverError> {
    if device.status != DeviceStatus::Active {
        return Err(DeliverError::Revoked);
    }
    let stored = device
        .push
        .as_ref()
        .map(|push| push.handle.as_str())
        .ok_or(DeliverError::NoHandle)?;
    let handle: ApnsHandle = stored.parse().map_err(|_| DeliverError::NoHandle)?;
    let result = sender.send(&handle, push).await;
    let mut details = push_details(push, &handle);
    let mut tx = pool.begin().await.map_err(StoreError::from)?;
    let (action, delivery) = match result {
        Ok(delivered) => {
            if let Some(apns_id) = delivered.apns_id {
                details.insert("apns_id".to_owned(), json!(apns_id.to_string()));
            }
            (PUSH_SENT, Delivery::Sent(delivered))
        }
        Err(error) => {
            let cleared_devices = if error.invalidates_handle() {
                devices::clear_push(&mut *tx, scope, stored).await?
            } else {
                0
            };
            let cleared = cleared_devices > 0;
            tracing::warn!(
                device_id = %device.id,
                kind = push.kind(),
                %error,
                cleared_devices,
                "push failed"
            );
            details.insert("error".to_owned(), json!(error.code()));
            if let Some(status) = error.status() {
                details.insert("status".to_owned(), json!(status));
            }
            if let Some(reason) = error.reason() {
                details.insert("reason".to_owned(), json!(reason.as_str()));
            }
            details.insert("cleared".to_owned(), json!(cleared));
            details.insert("cleared_devices".to_owned(), json!(cleared_devices));
            (PUSH_FAILED, Delivery::Failed { error, cleared })
        }
    };
    audit::append(
        &mut *tx,
        scope,
        &NewAuditEvent {
            actor: actor.to_owned(),
            action: action.to_owned(),
            target: Some(format!("device:{}", device.id)),
            details: Value::Object(details),
        },
    )
    .await?;
    tx.commit().await.map_err(StoreError::from)?;
    Ok(delivery)
}

fn test_account(accounts: &[ProfileAccountRow]) -> Option<Uuid> {
    accounts
        .iter()
        .find(|account| account.credential_mode == CredentialMode::Edge)
        .or_else(|| accounts.first())
        .map(|account| account.id)
}

pub async fn test(config: &Config, device_id: Uuid) -> Result<()> {
    if !config.push.is_direct() {
        bail!(
            "push.mode is not `direct` (HAIL_PUSH_MODE); `push test` sends through the direct APNs sender only"
        );
    }
    let sender = sender(&config.push)
        .context("invalid configuration")?
        .ok_or_else(|| anyhow!("push.mode is not `direct`"))?;
    let pool = db::pool(&config.database)?;
    let result = async {
        let scope = OrgScope::single(&pool)
            .await
            .context("cannot find the organisation")?;
        let device = devices::find(&pool, &scope, device_id)
            .await
            .context("cannot read the device")?
            .ok_or_else(|| anyhow!("no device {device_id}"))?;
        let accounts = assignments::profile_accounts_for_user(&pool, &scope, device.user_id)
            .await
            .context("cannot read the accounts of the device's user")?;
        let account_id = test_account(&accounts).ok_or_else(|| {
            anyhow!("the user of device {device_id} has no SIP account to name in the push")
        })?;
        let push = Push::Call(CallWake::new(account_id));
        match deliver(&pool, &scope, &device, &push, sender.as_ref(), CLI_ACTOR).await {
            Ok(Delivery::Sent(_)) => {
                println!("VoIP push sent to device {device_id}");
                Ok(())
            }
            Ok(Delivery::Failed {
                error,
                cleared: true,
            }) => Err(anyhow!(
                "{error}; the push registration of every device holding that token was cleared"
            )),
            Ok(Delivery::Failed { error, .. }) => Err(anyhow!(error)),
            Err(error) => Err(anyhow!("device {device_id}: {error}")),
        }
    }
    .await;
    pool.close().await;
    result
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use hail_proto::profile::CredentialMode;
    use serde_json::json;

    use super::*;
    use crate::config::DirectPush;
    use crate::store::assignments::ProfileServerRow;

    fn row(id: u128, mode: CredentialMode) -> ProfileAccountRow {
        ProfileAccountRow {
            id: Uuid::from_u128(id),
            aor: format!("sip:{id}@pbx.example"),
            auth_user: None,
            display_name: None,
            call_display: None,
            credential_mode: mode,
            unique_user_per_registration: false,
            server: ProfileServerRow {
                id: Uuid::from_u128(1000),
                domain: "pbx.example".to_owned(),
                label: None,
                port: None,
                settings: json!({}),
            },
        }
    }

    #[test]
    fn the_test_push_names_the_first_edge_account_else_the_first_account() {
        assert_eq!(test_account(&[]), None);
        let mixed = [
            row(1, CredentialMode::Static),
            row(2, CredentialMode::Edge),
            row(3, CredentialMode::Edge),
        ];
        assert_eq!(test_account(&mixed), Some(Uuid::from_u128(2)));
        let static_only = [
            row(4, CredentialMode::Static),
            row(5, CredentialMode::Static),
        ];
        assert_eq!(test_account(&static_only), Some(Uuid::from_u128(4)));
    }

    #[tokio::test]
    async fn push_test_refuses_without_direct_mode() {
        let env = BTreeMap::from([(
            "HAIL_DATABASE_URL".to_owned(),
            "postgres://hail@127.0.0.1:1/hail".to_owned(),
        )]);
        let config = Config::load(None, &env).unwrap();
        let error = test(&config, Uuid::nil()).await.unwrap_err().to_string();
        assert!(error.contains("push.mode is not `direct`"), "{error}");
    }

    #[test]
    fn an_unreadable_or_malformed_key_file_stops_the_start_without_key_material() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("apns.p8");
        let content = "-----BEGIN PRIVATE KEY-----\nTUlHSEFnRUFNQk1HQnlxR1NNNDlBZ0VHQ0NxR1NNNDlBd0VIQkcwd2F3SUJBUVFn\n-----END PRIVATE KEY-----\n";
        std::fs::write(&path, content).unwrap();
        let direct = |key_file| {
            PushConfig::Direct(DirectPush {
                key_file,
                key_id: "ABC123DEFG".to_owned(),
                team_id: "TEAM456789".to_owned(),
                topic: "dev.globalart.hail".to_owned(),
                base_url: None,
            })
        };
        let error = sender(&direct(path.clone())).unwrap_err().to_string();
        assert!(error.contains("apns.p8"), "{error}");
        assert!(error.contains("PKCS#8"), "{error}");
        assert!(!error.contains("TUlHSEFn"), "{error}");
        let missing = sender(&direct(dir.path().join("missing.p8")))
            .unwrap_err()
            .to_string();
        assert!(missing.contains("cannot read"), "{missing}");
        assert!(sender(&PushConfig::Off).unwrap().is_none());
    }
}
