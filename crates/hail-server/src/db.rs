use std::future::Future;
use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, Connection, PgConnection, PgPool};
use tokio::time::Instant;

use crate::config::DatabaseConfig;

const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_BACKOFF_START: Duration = Duration::from_millis(100);
const CONNECT_BACKOFF_MAX: Duration = Duration::from_secs(1);
const CANNOT_CONNECT_NOW: &str = "57P03";
const MIGRATIONS_TABLE: &str = "_sqlx_migrations";
const CANCEL_TIMEOUT: Duration = Duration::from_secs(2);
const SLOW_STATEMENT: Duration = Duration::from_secs(30);

pub enum Migration {
    Done,
    Interrupted,
}

pub fn migrator() -> Migrator {
    let mut migrator = sqlx::migrate!();
    migrator.set_ignore_missing(true);
    migrator
}

fn connect_options(config: &DatabaseConfig) -> Result<PgConnectOptions> {
    let options = PgConnectOptions::from_str(config.url.expose())
        .map_err(|_| anyhow::anyhow!("database url is not a valid PostgreSQL connection URL"))?;
    Ok(options
        .log_statements(log::LevelFilter::Debug)
        .log_slow_statements(log::LevelFilter::Warn, SLOW_STATEMENT))
}

pub fn describe_target(config: &DatabaseConfig) -> Result<String> {
    let options = connect_options(config)?;
    Ok(format!(
        "{}:{}/{}",
        options.get_host(),
        options.get_port(),
        options.get_database().unwrap_or_default()
    ))
}

pub fn pool(config: &DatabaseConfig) -> Result<PgPool> {
    let options = connect_options(config)?;
    Ok(PgPoolOptions::new()
        .max_connections(config.max_connections)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_lazy_with(options))
}

fn worth_retrying(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(io) => io.kind() == std::io::ErrorKind::ConnectionRefused,
        sqlx::Error::Database(database) => database.code().as_deref() == Some(CANNOT_CONNECT_NOW),
        _ => false,
    }
}

pub async fn connect(config: &DatabaseConfig) -> Result<PgConnection> {
    let options = connect_options(config)?;
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut backoff = CONNECT_BACKOFF_START;
    let mut last_error = None;
    loop {
        let attempt = tokio::time::timeout_at(deadline, PgConnection::connect_with(&options)).await;
        let error = match attempt {
            Ok(Ok(connection)) => return Ok(connection),
            Ok(Err(error)) => error,
            Err(_) => {
                return Err(match last_error {
                    Some(error) => anyhow::Error::from(error),
                    None => anyhow::anyhow!("no answer within {}s", CONNECT_TIMEOUT.as_secs()),
                }
                .context("cannot connect to the database"));
            }
        };
        if !worth_retrying(&error) || Instant::now() + backoff >= deadline {
            return Err(anyhow::Error::from(error).context("cannot connect to the database"));
        }
        last_error = Some(error);
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(CONNECT_BACKOFF_MAX);
    }
}

pub fn unknown_versions(applied: &[i64], known: &[i64]) -> Result<Vec<i64>> {
    let unknown: Vec<i64> = applied
        .iter()
        .copied()
        .filter(|version| !known.contains(version))
        .collect();
    if let Some(newest_known) = known.iter().copied().max() {
        let gaps: Vec<i64> = unknown
            .iter()
            .copied()
            .filter(|version| *version < newest_known)
            .collect();
        if !gaps.is_empty() {
            return Err(anyhow::anyhow!(
                "database has migrations {gaps:?} that this binary does not know, below its newest migration {newest_known}; the schema history does not match this release"
            ));
        }
    }
    Ok(unknown)
}

async fn applied_versions(connection: &mut PgConnection) -> Result<Vec<i64>> {
    let exists: bool = sqlx::query_scalar("select to_regclass($1) is not null")
        .bind(MIGRATIONS_TABLE)
        .fetch_one(&mut *connection)
        .await
        .context("cannot read the migration history")?;
    if !exists {
        return Ok(Vec::new());
    }
    sqlx::query_scalar("select version from _sqlx_migrations order by version")
        .fetch_all(&mut *connection)
        .await
        .context("cannot read the migration history")
}

pub async fn migrate(connection: &mut PgConnection, migrator: &Migrator) -> Result<()> {
    let applied = applied_versions(connection).await?;
    let known: Vec<i64> = migrator.iter().map(|migration| migration.version).collect();
    let unknown = unknown_versions(&applied, &known)?;
    if !unknown.is_empty() {
        tracing::warn!(
            versions = ?unknown,
            "database has migrations newer than this binary; continuing"
        );
    }
    migrator
        .run(&mut *connection)
        .await
        .context("database migration failed")
}

pub async fn migrate_until(
    config: &DatabaseConfig,
    migrator: &Migrator,
    stop: impl Future<Output = ()>,
) -> Result<Migration> {
    tokio::pin!(stop);
    let mut connection = tokio::select! {
        connection = connect(config) => connection?,
        () = &mut stop => return Ok(Migration::Interrupted),
    };
    let backend: i32 = tokio::select! {
        backend = sqlx::query_scalar("select pg_backend_pid()").fetch_one(&mut connection) => {
            backend.context("cannot read the migration backend id")?
        }
        () = &mut stop => return Ok(Migration::Interrupted),
    };
    let finished = tokio::select! {
        result = migrate(&mut connection, migrator) => Some(result),
        () = &mut stop => None,
    };
    match finished {
        Some(result) => {
            if let Err(error) = connection.close().await {
                tracing::warn!(%error, "cannot close the migration connection cleanly");
            }
            result.map(|()| Migration::Done)
        }
        None => {
            drop(connection);
            cancel_backend(config, backend).await;
            Ok(Migration::Interrupted)
        }
    }
}

async fn cancel_backend(config: &DatabaseConfig, backend: i32) {
    let attempt = async {
        let options = connect_options(config)?;
        let mut connection = PgConnection::connect_with(&options).await?;
        let cancelled: bool = sqlx::query_scalar("select pg_cancel_backend($1)")
            .bind(backend)
            .fetch_one(&mut connection)
            .await?;
        connection.close().await?;
        Ok::<bool, anyhow::Error>(cancelled)
    };
    match tokio::time::timeout(CANCEL_TIMEOUT, attempt).await {
        Ok(Ok(cancelled)) => {
            tracing::info!(
                backend,
                cancelled,
                "asked the database to cancel the interrupted migration"
            );
        }
        Ok(Err(error)) => {
            tracing::warn!(error = %format!("{error:#}"), "cannot cancel the interrupted migration");
        }
        Err(_) => {
            tracing::warn!(
                timeout_secs = CANCEL_TIMEOUT.as_secs(),
                "cannot cancel the interrupted migration in time"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_unknown_versions_pass_and_gaps_fail() {
        assert_eq!(unknown_versions(&[1, 2, 3], &[1]).unwrap(), vec![2, 3]);
        assert_eq!(unknown_versions(&[], &[1, 2]).unwrap(), Vec::<i64>::new());
        let error = unknown_versions(&[1, 2, 3], &[1, 3])
            .unwrap_err()
            .to_string();
        assert!(error.contains("[2]"));
    }
}
