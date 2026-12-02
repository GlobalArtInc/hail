use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use crate::config::{self, Config};
use crate::{healthcheck, logging, serve, tokens};

#[derive(Parser)]
#[command(name = "hail-server", version, about = "Hail server")]
pub struct Cli {
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        env = "HAIL_CONFIG",
        help = "TOML configuration file"
    )]
    pub config: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Apply pending migrations and run the HTTP server")]
    Serve,
    #[command(about = "Apply pending migrations and exit")]
    Migrate,
    #[command(about = "Exit 0 if /healthz on the local listener answers 200, 1 otherwise")]
    Healthcheck,
    #[command(about = "Manage the keys that sign access tokens")]
    Tokens {
        #[command(subcommand)]
        command: TokensCommand,
    },
}

#[derive(Subcommand)]
pub enum TokensCommand {
    #[command(about = "Retire the active signing key; servers switch to a new key within a minute")]
    RotateKey,
}

pub async fn run(cli: Cli) -> Result<()> {
    let env = config::process_env()?;
    let path = cli.config.as_deref();
    match cli.command {
        Command::Healthcheck => {
            let listen = config::load_listen(path, &env).context("invalid configuration")?;
            healthcheck::check(listen).await
        }
        Command::Serve => serve::serve(&start(path, &env)?).await,
        Command::Migrate => serve::migrate(&start(path, &env)?).await,
        Command::Tokens {
            command: TokensCommand::RotateKey,
        } => tokens::admin::rotate_key(&start(path, &env)?).await,
    }
}

fn start(path: Option<&Path>, env: &BTreeMap<String, String>) -> Result<Config> {
    let config = Config::load(path, env).context("invalid configuration")?;
    logging::init(&config.log);
    let unknown = config::unknown_env_keys(env);
    if !unknown.is_empty() {
        tracing::warn!(
            variables = ?unknown,
            "ignoring unknown HAIL_* environment variables"
        );
    }
    Ok(config)
}

pub fn render_error(error: &anyhow::Error) -> String {
    let mut rendered = String::new();
    for cause in error.chain() {
        let text = cause.to_string();
        if rendered.contains(&text) {
            continue;
        }
        if !rendered.is_empty() {
            rendered.push_str(": ");
        }
        rendered.push_str(&text);
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_errors_skip_causes_already_in_the_message() {
        let io = std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused");
        let error = anyhow::Error::from(sqlx::Error::Io(io)).context("cannot connect");
        assert_eq!(
            render_error(&error),
            "cannot connect: error communicating with database: connection refused"
        );
    }
}
