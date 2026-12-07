use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use hail_client::{Client, ClientConfig, ClientDeps, StartError};
use hail_core::auth::{AuthConfig, CallbackPages, Transport};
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
    }
}

#[cfg(feature = "mas")]
fn store_build_choice() -> Result<SecretStoreChoice, UnknownSecretStore> {
    Ok(SecretStoreChoice::Auto)
}

impl Launcher {
    #[cfg(not(feature = "mas"))]
    pub fn system() -> Launcher {
        Launcher::new(
            ClientDeps::system(),
            SecretStoreChoice::from_env_in_debug_builds,
        )
    }

    #[cfg(feature = "mas")]
    pub fn system() -> Launcher {
        Launcher::new(ClientDeps::system(), store_build_choice)
    }

    pub fn new(deps: ClientDeps, choice: StoreChoice) -> Launcher {
        Launcher { deps, choice }
    }

    pub async fn launch(&self, data_dir: PathBuf) -> Result<Client, LaunchError> {
        let secret_store = (self.choice)().map_err(LaunchError::SecretStore)?;
        let mut config = ClientConfig::new(data_dir, auth_config());
        config.secret_store = secret_store;
        Client::start(config, self.deps.clone())
            .await
            .map_err(LaunchError::Client)
    }
}

#[cfg(test)]
mod tests {
    use hail_core::secrets::SecretStoreChoice;

    use super::{Launcher, StoreChoice};

    #[cfg(feature = "mas")]
    #[test]
    fn the_store_build_always_asks_for_the_system_keychain() {
        let choice = Launcher::system().choice;
        assert!(std::ptr::fn_addr_eq(
            choice,
            super::store_build_choice as StoreChoice
        ));
        assert_eq!(choice(), Ok(SecretStoreChoice::Auto));
    }

    #[cfg(not(feature = "mas"))]
    #[test]
    fn the_system_launcher_reads_the_store_variable_only_in_debug_builds() {
        let debug_only: StoreChoice = SecretStoreChoice::from_env_in_debug_builds;
        let always: StoreChoice = SecretStoreChoice::from_env;
        assert!(
            !std::ptr::fn_addr_eq(debug_only, always),
            "the two store choices must stay distinguishable"
        );
        assert!(std::ptr::fn_addr_eq(Launcher::system().choice, debug_only));
    }
}
