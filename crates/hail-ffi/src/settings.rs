use std::path::Path;
use std::time::Duration;

use hail_client::{ClientConfig, LifecyclePhase};
use hail_core::auth::{AuthConfig, CallbackPages, RedirectMode, Transport};
use hail_core::secrets::SecretStoreChoice;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use hail_sip::{TlsPolicy, TlsTrust};

pub(crate) const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const LOOPBACK_HTTP_WARNING: &str =
    "plain HTTP is allowed for loopback hosts: a password crosses loopback in clear";
#[cfg(target_os = "android")]
const APP: &str = "hail-android";
#[cfg(not(target_os = "android"))]
const APP: &str = "hail-ios";
#[cfg(target_os = "android")]
const USER_AGENT_PRODUCT: &str = "Hail-Android";
#[cfg(not(target_os = "android"))]
const USER_AGENT_PRODUCT: &str = "Hail-iOS";
const BROWSER_TIMEOUT: Duration = Duration::from_secs(600);
pub(crate) const CALLBACK_SCHEME: &str = "dev.globalart.hail";
const APP_REDIRECT: &str = "dev.globalart.hail:/oauth/callback";
#[cfg(target_os = "android")]
const PAGE: &str = "Hail for Android signs in through the app redirect.";
#[cfg(not(target_os = "android"))]
const PAGE: &str = "Hail for iOS signs in through the app redirect.";
const MAX_PATH_BYTES: usize = 1024;
const MAX_VERSION_BYTES: usize = 32;
const MAX_CA_FILES: usize = 8;
const MAX_PUSH_ISSUERS: usize = 8;
const MAX_ISSUER_BYTES: usize = 256;

#[derive(Debug, Clone, uniffi::Record)]
pub struct CoreSettings {
    pub data_dir: String,
    pub app_version: String,
    pub sip_ca_files: Vec<String>,
    pub allow_loopback_http: bool,
    #[uniffi(default = false)]
    pub start_in_background: bool,
    #[uniffi(default = [])]
    pub direct_push_issuers: Vec<String>,
    #[uniffi(default = None)]
    pub cache_dir: Option<String>,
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

fn push_issuers(issuers: &[String]) -> Result<Vec<String>, &'static str> {
    if issuers.len() > MAX_PUSH_ISSUERS {
        return Err("more than 8 direct push issuers were given");
    }
    let usable = issuers
        .iter()
        .all(|issuer| issuer.len() <= MAX_ISSUER_BYTES && ClientConfig::is_push_issuer(issuer));
    if !usable {
        return Err("a direct push issuer is not an http or https origin");
    }
    Ok(issuers.to_vec())
}

fn auth_config(app_version: &str, allow_loopback_http: bool) -> AuthConfig {
    AuthConfig {
        client_id: if cfg!(target_os = "android") {
            ClientId::Android
        } else {
            ClientId::Ios
        },
        client_info: ClientInfo {
            app: APP.to_owned(),
            version: app_version.to_owned(),
            core: CORE_VERSION.to_owned(),
            platform: if cfg!(target_os = "android") {
                Platform::Android
            } else {
                Platform::Ios
            },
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
    let cache_dir = match settings.cache_dir.as_deref() {
        None => None,
        Some(text) => Some(
            usable_path(text)
                .ok_or("the cache directory is not an absolute path")?
                .to_path_buf(),
        ),
    };
    let tls_trust = tls_trust(&settings.sip_ca_files)?;
    let direct_push_issuers = push_issuers(&settings.direct_push_issuers)?;
    let auth = auth_config(&settings.app_version, settings.allow_loopback_http);
    let mut config = ClientConfig::new(data_dir, auth);
    config.cache_dir = cache_dir;
    config.initial_phase = if settings.start_in_background {
        LifecyclePhase::Background
    } else {
        LifecyclePhase::Foreground
    };
    config.direct_push_issuers = direct_push_issuers;
    config.secret_store = SecretStoreChoice::Auto;
    #[cfg(target_os = "android")]
    {
        config.engine.dns_servers =
            std::fs::read_to_string(std::path::Path::new(&settings.data_dir).join("dns.txt"))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| line.parse().ok())
                .collect();
    }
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
            start_in_background: false,
            direct_push_issuers: Vec::new(),
            cache_dir: None,
        }
    }

    #[test]
    fn a_push_launch_starts_the_core_in_the_background_with_its_issuers() {
        let plain = client_config(&settings()).unwrap();
        assert_eq!(plain.initial_phase, LifecyclePhase::Foreground);
        assert!(plain.direct_push_issuers.is_empty());
        let mut woken = settings();
        woken.start_in_background = true;
        woken.direct_push_issuers = vec!["https://hail.example.org".to_owned()];
        let config = client_config(&woken).unwrap();
        assert_eq!(config.initial_phase, LifecyclePhase::Background);
        assert_eq!(config.direct_push_issuers, ["https://hail.example.org"]);
    }

    #[test]
    fn a_direct_push_issuer_that_is_not_an_origin_is_refused() {
        let long = format!("https://{}.example.org", "a".repeat(MAX_ISSUER_BYTES));
        for issuers in [
            vec!["hail.example.org".to_owned()],
            vec!["https://hail.example.org/path".to_owned()],
            vec![long],
            vec!["https://hail.example.org".to_owned(); MAX_PUSH_ISSUERS + 1],
        ] {
            let mut bad = settings();
            bad.direct_push_issuers = issuers;
            assert!(client_config(&bad).is_err());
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
    fn the_picture_cache_lives_only_in_an_absolute_cache_directory() {
        assert_eq!(client_config(&settings()).unwrap().cache_dir, None);
        let mut cached = settings();
        let dir = std::env::temp_dir().join("Caches");
        cached.cache_dir = Some(dir.to_string_lossy().into_owned());
        assert_eq!(client_config(&cached).unwrap().cache_dir, Some(dir));
        for bad in ["Caches", "", "/tmp/a\nb"] {
            let mut refused = settings();
            refused.cache_dir = Some(bad.to_owned());
            assert!(client_config(&refused).is_err(), "{bad:?}");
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
