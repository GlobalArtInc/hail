use anyhow::{Context, Result, anyhow};
use time::OffsetDateTime;

use super::keys;
use crate::config::Config;
use crate::db;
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
