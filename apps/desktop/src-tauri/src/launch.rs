use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use hail_client::{Client, ClientConfig, ClientDeps, StartError};
use hail_core::auth::{AuthConfig, CallbackPages, RedirectMode, Transport};
use hail_core::secrets::{SecretStoreChoice, UnknownSecretStore};
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;

const APP: &str = "hail-desktop";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const BROWSER_TIMEOUT: Duration = Duration::from_secs(600);
const SIGNED_IN_PAGE: &str = "You are signed in to Hail. You can close this page.";
const SIGN_IN_FAILED_PAGE: &str =
    "Hail could not finish signing in. Go back to Hail and try again.";

#[cfg(target_os = "macos")]
const PLATFORM: Platform = Platform::Macos;
#[cfg(target_os = "windows")]
const PLATFORM: Platform = Platform::Windows;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM: Platform = Platform::Linux;

pub type StoreChoice = fn() -> Result<SecretStoreChoice, UnknownSecretStore>;

fn user_agent() -> String {
    format!("Hail/{VERSION}")
}

#[cfg(all(feature = "mas", feature = "preview-keychain"))]
compile_error!("a store build (mas) never keeps secrets in the login keychain (preview-keychain)");

#[cfg(feature = "mas")]
const SYSTEM_STORE_CHOICE: StoreChoice = store_build_choice;

#[cfg(all(not(feature = "mas"), not(feature = "preview-keychain")))]
const SYSTEM_STORE_CHOICE: StoreChoice = SecretStoreChoice::from_env_in_debug_builds;

#[cfg(all(not(feature = "mas"), feature = "preview-keychain"))]
const SYSTEM_STORE_CHOICE: StoreChoice = SecretStoreChoice::from_env_preferring_login_keychain;

#[derive(Debug)]
pub enum LaunchError {
    SecretStore(UnknownSecretStore),
    Client(StartError),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaunchError::SecretStore(error) => write!(f, "{error}"),
            LaunchError::Client(error) => write!(f, "{error}"),
        }
    }
}

#[derive(Clone)]
pub struct Launcher {
    deps: ClientDeps,
    choice: StoreChoice,
    cache_dir: Option<PathBuf>,
}

pub fn auth_config() -> AuthConfig {
    AuthConfig {
        client_id: ClientId::Desktop,
        client_info: ClientInfo {
            app: APP.to_owned(),
            version: VERSION.to_owned(),
            core: VERSION.to_owned(),
            platform: PLATFORM,
            caps: Vec::new(),
        },
        transport: Transport::Tls,
        callback_pages: CallbackPages {
            success: SIGNED_IN_PAGE.to_owned(),
            failure: SIGN_IN_FAILED_PAGE.to_owned(),
        },
        browser_timeout: BROWSER_TIMEOUT,
        redirect: RedirectMode::Loopback,
    }
}

#[cfg(feature = "mas")]
fn store_build_choice() -> Result<SecretStoreChoice, UnknownSecretStore> {
    Ok(SecretStoreChoice::Auto)
}

impl Launcher {
    pub fn system() -> Launcher {
        Launcher::new(ClientDeps::system(), SYSTEM_STORE_CHOICE)
    }

    pub fn new(deps: ClientDeps, choice: StoreChoice) -> Launcher {
        Launcher {
            deps,
            choice,
            cache_dir: None,
        }
    }

    pub fn with_cache_dir(mut self, cache_dir: Option<PathBuf>) -> Launcher {
        self.cache_dir = cache_dir;
        self
    }

    pub async fn launch(&self, data_dir: PathBuf) -> Result<Client, LaunchError> {
        let secret_store = (self.choice)().map_err(LaunchError::SecretStore)?;
        let mut config = ClientConfig::new(data_dir, auth_config());
        config.cache_dir = self.cache_dir.clone();
        config.secret_store = secret_store;
        config.engine.user_agent = user_agent();
        Client::start(config, self.deps.clone())
            .await
            .map_err(LaunchError::Client)
    }
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
