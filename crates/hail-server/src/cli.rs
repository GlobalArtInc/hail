use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use crate::config::{self, Config};
use crate::{logging, serve};

#[derive(Parser)]
#[command(name = "hail-server", version, about = "Hail server")]
pub struct Cli {
    #[arg(
        long,
        global = true,
        value_name = "PATH",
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
}

pub async fn run(cli: Cli) -> Result<()> {
    let env = config::process_env()?;
    let config = Config::load(cli.config.as_deref(), &env).context("invalid configuration")?;
    logging::init(&config.log);
    match cli.command {
        Command::Serve => serve::serve(&config).await,
        Command::Migrate => serve::migrate(&config).await,
    }
}
