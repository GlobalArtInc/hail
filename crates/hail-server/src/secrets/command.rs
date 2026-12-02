use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use super::{KekUsage, Keyring, PgSecretStore, SecretError, generate_key_file};
use crate::config::Config;
use crate::db;

const ROTATE_BATCH: NonZeroU32 = NonZeroU32::new(500).unwrap();

pub fn generate(out: &Path) -> Result<()> {
    let id = generate_key_file(out)?;
    println!(
        "wrote key encryption key {id} to {}; back it up apart from database dumps",
        out.display()
    );
    Ok(())
}

pub async fn status(config: Config) -> Result<()> {
    let store = open(config).await?;
    let usage = store.usage().await.context("cannot count the secrets")?;
    print!("{}", render_status(&store, &usage));
    Ok(())
}

pub async fn check(config: Config) -> Result<()> {
    let store = open(config).await?;
    let usage = match store.verify().await {
        Ok(usage) => usage,
        Err(error) => {
            let context = error.start_context();
            return Err(anyhow::Error::from(error).context(context));
        }
    };
    let secrets: i64 = usage.iter().map(|entry| entry.secrets).sum();
    println!(
        "ok: the configured keys open the sampled rows of all {secrets} secrets wrapped by {} key encryption keys",
        usage.len()
    );
    Ok(())
}

pub async fn rotate(config: Config) -> Result<()> {
    let store = open(config).await?;
    let report = match store.rotate(ROTATE_BATCH).await {
        Ok(report) => report,
        Err(error @ SecretError::KeyUnavailable { .. }) => {
            return Err(anyhow::Error::from(error).context("rotation refused before any change"));
        }
        Err(error) => {
            return Err(anyhow::Error::from(error).context(
                "rotation stopped; batches already committed stay readable, run it again",
            ));
        }
    };
    println!(
        "re-wrapped {} secrets under key encryption key {}",
        report.rewrapped,
        store.current_kek()
    );
    for row in &report.failed {
        println!("skipped {row}");
    }
    if report.remaining > 0 {
        println!(
            "{} secrets were written under another key encryption key during the rotation",
            report.remaining
        );
    }
    if !report.failed.is_empty() || report.remaining > 0 {
        anyhow::bail!(
            "rotation incomplete: {} secrets could not be re-wrapped and {} were left under another key; they stay readable with the key that wraps them, so keep it configured and run the rotation again",
            report.failed.len(),
            report.remaining
        );
    }
    Ok(())
}

async fn open(mut config: Config) -> Result<PgSecretStore> {
    let keyring = Keyring::load(&mut config.secrets).context("invalid configuration")?;
    let pool = db::pool(&config.database)?;
    let migrated: bool = sqlx::query_scalar("select to_regclass('secret') is not null")
        .fetch_one(&pool)
        .await
        .context("cannot query the database")?;
    if !migrated {
        anyhow::bail!("the secret table does not exist; run `hail-server migrate` first");
    }
    Ok(PgSecretStore::new(pool, Arc::new(keyring)))
}

fn render_status(store: &PgSecretStore, usage: &[KekUsage]) -> String {
    let current = store.current_kek();
    let previous = store.previous_keks();
    let listed = if previous.is_empty() {
        "none".to_owned()
    } else {
        previous
            .iter()
            .map(|id| id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut text =
        format!("current key encryption key: {current}\nprevious key encryption keys: {listed}\n");
    if usage.is_empty() {
        text.push_str("no secrets are stored\n");
    }
    for entry in usage {
        let role = if &entry.kek_id == current {
            "current"
        } else if previous.contains(&entry.kek_id) {
            "previous"
        } else {
            "not configured"
        };
        text.push_str(&format!(
            "{} wraps {} secrets ({role})\n",
            entry.kek_id, entry.secrets
        ));
    }
    text
}
