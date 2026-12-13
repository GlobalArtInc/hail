use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use uuid::Uuid;

use crate::bootstrap::{self, Mode};
use crate::config::{self, Config};
use crate::secrets::command as keys;
use crate::{healthcheck, logging, push, serve, tokens};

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
    #[command(
        subcommand,
        about = "Manage the key encryption keys of the secret store"
    )]
    Keys(KeysCommand),
    #[command(subcommand, about = "Manage the keys that sign access tokens")]
    Tokens(TokensCommand),
    #[command(subcommand, about = "Manage administrator accounts")]
    Admin(AdminCommand),
    #[command(subcommand, about = "Check mobile push delivery")]
    Push(PushCommand),
}

#[derive(Subcommand)]
pub enum PushCommand {
    #[command(
        about = "Send a test VoIP push to one device through the direct APNs sender",
        long_about = "Send a test VoIP push to one device through the direct APNs sender (push.mode = \"direct\"). The push carries a new wake id and the id of the first edge account of the device's user, else its first account, and nothing else.\n\n\
Only the outcome is printed. When APNs answers that the device token is no longer valid, the device's push registration is cleared. Every attempt is written to the audit log as push_sent or push_failed."
    )]
    Test {
        #[arg(long, value_name = "ID", help = "Id of the device to push to")]
        device: Uuid,
    },
}

#[derive(Subcommand)]
pub enum AdminCommand {
    #[command(
        about = "Create the organisation and the first administrator on a database without accounts",
        long_about = "Create the organisation and the first administrator on a database without accounts. It refuses to run once any account exists.\n\n\
Without --password-file a random one-time password is printed once to standard output and stored nowhere in clear. Either way the first sign-in asks for a new password."
    )]
    Init {
        #[arg(
            long,
            value_name = "ADDRESS",
            help = "E-mail address the administrator signs in with"
        )]
        email: String,
        #[arg(
            long,
            value_name = "PATH",
            help = "File holding the first password; one trailing line break is ignored"
        )]
        password_file: Option<PathBuf>,
    },
    #[command(
        about = "Set a new password for an account and sign it out everywhere",
        long_about = "Set a new password for an account and sign it out everywhere: its sessions and refresh tokens are revoked and its unused sign-in codes are deleted.\n\n\
Without --password-file a random one-time password is printed once to standard output and stored nowhere in clear. Either way the next sign-in asks for a new password. Use it when a production start refuses a development account."
    )]
    ResetPassword {
        #[arg(long, value_name = "ADDRESS", help = "Name the account signs in with")]
        email: String,
        #[arg(
            long,
            value_name = "PATH",
            help = "File holding the new password; one trailing line break is ignored"
        )]
        password_file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum TokensCommand {
    #[command(
        about = "Rotate the signing key: servers switch to a new key within a minute",
        long_about = "Rotate the signing key. Without --purge-old the active key is retired and running servers switch to a new key within a minute; tokens it signed stay valid until they expire.\n\n\
With --purge-old --yes a new key is activated at once and every other key is removed, so every access token signed before is refused within a minute: use it when a signing key may have leaked."
    )]
    RotateKey {
        #[arg(
            long,
            help = "Remove every previous key at once; all access tokens they signed stop working"
        )]
        purge_old: bool,
        #[arg(long, requires = "purge_old", help = "Confirm --purge-old")]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum KeysCommand {
    #[command(
        about = "Write a new random key encryption key to a new file readable only by its owner"
    )]
    Generate {
        #[arg(
            long,
            value_name = "PATH",
            help = "File to create; an existing file is never overwritten"
        )]
        out: PathBuf,
    },
    #[command(
        about = "Show the configured key encryption keys and how many secrets each one wraps"
    )]
    Status,
    #[command(
        about = "Check that the configured keys open the stored secrets, as serve does at start"
    )]
    Check,
    #[command(
        about = "Re-wrap every data key under the current key encryption key",
        long_about = "Re-wrap every data key under the current key encryption key. Data is not re-encrypted.\n\n\
Procedure:\n\
1. Create the new key with `hail-server keys generate --out <file>`.\n\
2. On every replica set secrets.kek_file to the new key and secrets.previous_keks_files to the old one, then restart it.\n\
3. Run `hail-server keys rotate`; run it again if it reports secrets left under another key.\n\
4. Run `hail-server keys status` and check that only the current key wraps secrets.\n\
5. Remove the old key from secrets.previous_keks_files on every replica."
    )]
    Rotate,
}

pub async fn run(cli: Cli) -> Result<()> {
    let mut env = config::process_env()?;
    let path = cli.config.as_deref();
    match cli.command {
        Command::Healthcheck => {
            let listen = config::load_listen(path, &env).context("invalid configuration")?;
            healthcheck::check(listen).await
        }
        Command::Serve => {
            let config = start(path, &mut env)?;
            let mode = Mode::from_env(&env).context("invalid configuration")?;
            serve::serve(config, mode).await
        }
        Command::Admin(AdminCommand::Init {
            email,
            password_file,
        }) => bootstrap::init(&start(path, &mut env)?, &email, password_file.as_deref()).await,
        Command::Admin(AdminCommand::ResetPassword {
            email,
            password_file,
        }) => {
            bootstrap::reset_password(start(path, &mut env)?, &email, password_file.as_deref())
                .await
        }
        Command::Migrate => serve::migrate(&start(path, &mut env)?).await,
        Command::Push(PushCommand::Test { device }) => {
            push::test(&start(path, &mut env)?, device).await
        }
        Command::Keys(KeysCommand::Generate { out }) => keys::generate(&out),
        Command::Keys(KeysCommand::Status) => keys::status(start(path, &mut env)?).await,
        Command::Keys(KeysCommand::Check) => keys::check(start(path, &mut env)?).await,
        Command::Keys(KeysCommand::Rotate) => keys::rotate(start(path, &mut env)?).await,
        Command::Tokens(TokensCommand::RotateKey { purge_old, yes }) => {
            let config = start(path, &mut env)?;
            match (purge_old, yes) {
                (false, _) => tokens::admin::rotate_key(&config).await,
                (true, true) => tokens::admin::purge_keys(config).await,
                (true, false) => Err(anyhow::anyhow!(
                    "--purge-old signs out every client whose access token was signed by a previous key; add --yes to confirm"
                )),
            }
        }
    }
}

fn start(path: Option<&Path>, env: &mut BTreeMap<String, String>) -> Result<Config> {
    let loaded = Config::load(path, env);
    config::forget_secret_env(env);
    let config = loaded.context("invalid configuration")?;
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
