use std::path::PathBuf;
use std::time::Duration;

use hail_core::auth::{AuthConfig, CallbackPages, RedirectMode, Transport};
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const APP: &str = "hail-cli";
const BROWSER_TIMEOUT: Duration = Duration::from_secs(600);
const DATA_DIR_NAME: &str = "hail-cli";
pub const LOOPBACK_HTTP_WARNING: &str =
    "plain HTTP is allowed for loopback hosts: a password crosses loopback in clear";
const PAGE: &str = "The browser sign-in is not used by hail-cli.";

#[cfg(target_os = "macos")]
const PLATFORM: Platform = Platform::Macos;
#[cfg(target_os = "windows")]
const PLATFORM: Platform = Platform::Windows;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM: Platform = Platform::Linux;

pub fn auth_config(allow_loopback_http: bool) -> AuthConfig {
    AuthConfig {
        client_id: ClientId::Cli,
        client_info: ClientInfo {
            app: APP.to_owned(),
            version: VERSION.to_owned(),
            core: VERSION.to_owned(),
            platform: PLATFORM,
            caps: Vec::new(),
        },
        transport: if allow_loopback_http {
            Transport::TlsOrLoopbackHttp
        } else {
            Transport::Tls
        },
        callback_pages: CallbackPages {
            success: PAGE.to_owned(),
            failure: PAGE.to_owned(),
        },
        browser_timeout: BROWSER_TIMEOUT,
        redirect: RedirectMode::Loopback,
    }
}

pub fn user_agent() -> String {
    format!("{APP}/{VERSION}")
}

fn absolute(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

#[cfg(target_os = "macos")]
pub fn default_data_dir() -> Option<PathBuf> {
    let home = absolute(std::env::var_os("HOME"))?;
    Some(
        home.join("Library")
            .join("Application Support")
            .join(DATA_DIR_NAME),
    )
}

#[cfg(not(target_os = "macos"))]
pub fn default_data_dir() -> Option<PathBuf> {
    if let Some(base) = absolute(std::env::var_os("XDG_DATA_HOME")) {
        return Some(base.join(DATA_DIR_NAME));
    }
    let home = absolute(std::env::var_os("HOME"))?;
    Some(home.join(".local").join("share").join(DATA_DIR_NAME))
}
