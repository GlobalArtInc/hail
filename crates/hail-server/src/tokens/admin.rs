use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use time::OffsetDateTime;

use super::keys::{self, KeyRing};
use super::{SystemClock, TokenSettings};
use crate::config::Config;
use crate::db;
use crate::secrets::{Keyring, PgSecretStore};
use crate::store::OrgScope;

const CLI_ACTOR: &str = "cli";

pub async fn rotate_key(config: &Config) -> Result<()> {
    let pool = db::pool(&config.database)?;
    let result = async {
        let scope = OrgScope::single(&pool)
            .await
            .context("cannot find the organisation")?;
        let kid = keys::request_rotation(&pool, &scope, OffsetDateTime::now_utc(), CLI_ACTOR)
            .await
            .context("cannot request a signing key rotation")?;
        let kid = kid.ok_or_else(|| {
            anyhow!("no active signing key exists; the server creates one when it starts")
        })?;
        println!(
            "signing key {kid} is due for rotation; a running server replaces it within {} seconds, otherwise the next start does",
            keys::KEY_SET_MAX_AGE.as_secs()
        );
        Ok(())
    }
    .await;
    pool.close().await;
    result
}

pub async fn purge_keys(mut config: Config) -> Result<()> {
    let keyring = Keyring::load(&mut config.secrets).context("invalid configuration")?;
    let pool = db::pool(&config.database)?;
    let result = async {
        let scope = OrgScope::single(&pool)
            .await
            .context("cannot find the organisation")?;
        let settings = TokenSettings::without_issuer(&config.tokens);
        let ring = Arc::new(KeyRing::new(
            pool.clone(),
            Arc::new(PgSecretStore::new(pool.clone(), Arc::new(keyring))),
            Arc::new(SystemClock),
            settings.signing_key_rotation,
            settings.access_ttl,
        ));
        let purge = ring
            .purge_previous(&scope, CLI_ACTOR)
            .await
            .context("cannot replace the signing keys")?;
        println!(
            "signing key {} is active; removed {} previous keys ({}); running servers refuse their tokens within {} seconds",
            purge.kid,
            purge.removed.len(),
            if purge.removed.is_empty() {
                "none".to_owned()
            } else {
                purge.removed.join(", ")
            },
            keys::KEY_SET_MAX_AGE.as_secs()
        );
        Ok(())
    }
    .await;
    pool.close().await;
    result
}
