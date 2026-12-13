use std::path::Path;
use std::time::Duration;

use hail_client::ClientConfig;
use hail_core::auth::{AuthConfig, CallbackPages, RedirectMode, Transport};
use hail_core::secrets::SecretStoreChoice;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use hail_sip::{TlsPolicy, TlsTrust};

pub(crate) const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const LOOPBACK_HTTP_WARNING: &str =
    "plain HTTP is allowed for loopback hosts: a password crosses loopback in clear";
const APP: &str = "hail-ios";
const USER_AGENT_PRODUCT: &str = "Hail-iOS";
const BROWSER_TIMEOUT: Duration = Duration::from_secs(600);
pub(crate) const CALLBACK_SCHEME: &str = "dev.globalart.hail";
const APP_REDIRECT: &str = "dev.globalart.hail:/oauth/callback";
const PAGE: &str = "Hail for iOS signs in through the app redirect.";
const MAX_PATH_BYTES: usize = 1024;
const MAX_VERSION_BYTES: usize = 32;
const MAX_CA_FILES: usize = 8;

#[derive(Debug, Clone, uniffi::Record)]
pub struct CoreSettings {
    pub data_dir: String,
    pub app_version: String,
    pub sip_ca_files: Vec<String>,
    pub allow_loopback_http: bool,
}

fn usable_path(text: &str) -> Option<&Path> {
    let path = Path::new(text);
    let clean = !text.is_empty()
        && text.len() <= MAX_PATH_BYTES
        && path.is_absolute()
        && !text.chars().any(char::is_control);
    clean.then_some(path)
}

fn usable_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= MAX_VERSION_BYTES
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
}

fn tls_trust(files: &[String]) -> Result<TlsTrust, &'static str> {
    if files.is_empty() {
        return Ok(TlsTrust::SystemRoots);
    }
    if files.len() > MAX_CA_FILES {
        return Err("more than 8 CA files were given");
    }
    let mut paths = Vec::with_capacity(files.len());
    for file in files {
        let path = usable_path(file).ok_or("a CA file path is not an absolute path")?;
        if !path.is_file() {
            return Err("a CA file does not exist");
        }
        paths.push(path.to_path_buf());
    }
    Ok(TlsTrust::CaFiles(paths))
}

fn auth_config(app_version: &str, allow_loopback_http: bool) -> AuthConfig {
    AuthConfig {
        client_id: ClientId::Ios,
        client_info: ClientInfo {
            app: APP.to_owned(),
            version: app_version.to_owned(),
            core: CORE_VERSION.to_owned(),
            platform: Platform::Ios,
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
        redirect: RedirectMode::App {
            uri: APP_REDIRECT.to_owned(),
        },
    }
}

pub(crate) fn client_config(settings: &CoreSettings) -> Result<ClientConfig, &'static str> {
    let data_dir = usable_path(&settings.data_dir)
        .ok_or("the data directory is not an absolute path")?
        .to_path_buf();
    if !usable_version(&settings.app_version) {
        return Err("the app version is not 1 to 32 letters, digits, dots, dashes or pluses");
    }
    let tls_trust = tls_trust(&settings.sip_ca_files)?;
    let auth = auth_config(&settings.app_version, settings.allow_loopback_http);
    let mut config = ClientConfig::new(data_dir, auth);
    config.secret_store = SecretStoreChoice::Auto;
    config.engine.tls_trust = tls_trust;
    config.engine.tls_policy = TlsPolicy::VerifyServer;
    config.engine.user_agent = format!("{USER_AGENT_PRODUCT}/{}", settings.app_version);
    Ok(config)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn settings() -> CoreSettings {
        CoreSettings {
            data_dir: std::env::temp_dir().to_string_lossy().into_owned(),
            app_version: "1.2.3".to_owned(),
            sip_ca_files: Vec::new(),
            allow_loopback_http: false,
        }
    }

    #[test]
    fn the_ios_client_verifies_tls_and_names_itself() {
        let config = client_config(&settings()).unwrap();
        assert_eq!(config.auth.client_id, ClientId::Ios);
        assert_eq!(config.auth.client_info.platform, Platform::Ios);
        assert_eq!(config.auth.transport, Transport::Tls);
        assert_eq!(config.engine.tls_trust, TlsTrust::SystemRoots);
        assert_eq!(config.engine.tls_policy, TlsPolicy::VerifyServer);
        assert_eq!(config.engine.user_agent, "Hail-iOS/1.2.3");
        assert_eq!(
            config.auth.redirect,
            RedirectMode::App {
                uri: format!("{CALLBACK_SCHEME}:/oauth/callback")
            }
        );
        let mut loopback = settings();
        loopback.allow_loopback_http = true;
        assert_eq!(
            client_config(&loopback).unwrap().auth.transport,
            Transport::TlsOrLoopbackHttp
        );
    }

    #[test]
    fn a_version_that_could_break_a_header_is_refused() {
        for version in ["", "1.0\r\nX-Evil: 1", "1 0", "1;2", &"9".repeat(33)] {
            let mut bad = settings();
            bad.app_version = version.to_owned();
            assert!(client_config(&bad).is_err(), "{version:?}");
        }
    }

    #[test]
    fn a_relative_data_dir_and_a_missing_ca_file_are_refused() {
        let mut relative = settings();
        relative.data_dir = "hail".to_owned();
        assert!(client_config(&relative).is_err());
        let mut missing = settings();
        missing.sip_ca_files = vec!["/nonexistent/ca.pem".to_owned()];
        assert!(client_config(&missing).is_err());
        let mut present = settings();
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        present.sip_ca_files = vec![file.to_owned()];
        assert_eq!(
            client_config(&present).unwrap().engine.tls_trust,
            TlsTrust::CaFiles(vec![PathBuf::from(file)])
        );
    }
}
