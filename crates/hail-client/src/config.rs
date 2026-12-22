use std::path::PathBuf;
use std::sync::Arc;

use hail_core::accounts::ManualConfig;
use hail_core::audio::{AudioBackend, AudioError, platform_backend};
use hail_core::auth::{
    AuthConfig, BrowserOpener, Clock, SecretStore, SrvLookup, SystemBrowser, SystemClock, SystemSrv,
};
use hail_core::network::{NetworkWatch, SystemNetwork, WatchSettings};
use hail_core::provisioning::ProvisioningConfig;
use hail_core::secrets::{Backend, SecretStoreChoice, open_secret_store};
use hail_sip::EngineConfig;
use url::{Origin, Url};

use crate::engine::{StartEngine, start_sip_engine};
use crate::request::LifecyclePhase;

pub type OpenSecretStore =
    Arc<dyn Fn(SecretStoreChoice) -> (Arc<dyn SecretStore>, Backend) + Send + Sync>;
pub type OpenAudio = Arc<dyn Fn() -> Result<Arc<dyn AudioBackend>, AudioError> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub data_dir: PathBuf,
    pub cache_dir: Option<PathBuf>,
    pub secret_store: SecretStoreChoice,
    pub auth: AuthConfig,
    pub engine: EngineConfig,
    pub provisioning: ProvisioningConfig,
    pub manual: ManualConfig,
    pub network: WatchSettings,
    pub initial_phase: LifecyclePhase,
    pub direct_push_issuers: Vec<String>,
}

impl ClientConfig {
    pub fn new(data_dir: impl Into<PathBuf>, auth: AuthConfig) -> ClientConfig {
        ClientConfig {
            data_dir: data_dir.into(),
            cache_dir: None,
            secret_store: SecretStoreChoice::Auto,
            auth,
            engine: EngineConfig::default(),
            provisioning: ProvisioningConfig::default(),
            manual: ManualConfig::default(),
            network: WatchSettings::default(),
            initial_phase: LifecyclePhase::Foreground,
            direct_push_issuers: Vec::new(),
        }
    }

    pub fn is_push_issuer(text: &str) -> bool {
        listed_origin(text).is_some()
    }

    pub fn allows_direct_push(&self, issuer: &Url) -> bool {
        direct_push_allowed(&self.direct_push_issuers, issuer)
    }
}

pub(crate) fn direct_push_allowed(issuers: &[String], issuer: &Url) -> bool {
    if !matches!(issuer.scheme(), "https" | "http") {
        return false;
    }
    let origin = issuer.origin();
    issuers
        .iter()
        .filter_map(|listed| listed_origin(listed))
        .any(|listed| listed == origin)
}

fn listed_origin(text: &str) -> Option<Origin> {
    let url = Url::parse(text).ok()?;
    let plain = matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    plain.then(|| url.origin())
}

#[derive(Clone)]
pub struct ClientDeps {
    pub secret_store: OpenSecretStore,
    pub engine: StartEngine,
    pub audio: OpenAudio,
    pub clock: Arc<dyn Clock>,
    pub browser: Arc<dyn BrowserOpener>,
    pub srv: Arc<dyn SrvLookup>,
    pub network: Arc<dyn NetworkWatch>,
}

impl ClientDeps {
    pub fn system() -> ClientDeps {
        ClientDeps {
            secret_store: Arc::new(open_secret_store),
            engine: Arc::new(start_sip_engine),
            audio: Arc::new(platform_backend),
            clock: Arc::new(SystemClock),
            browser: Arc::new(SystemBrowser),
            srv: Arc::new(SystemSrv),
            network: Arc::new(SystemNetwork),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hail_core::auth::{CallbackPages, RedirectMode, Transport};
    use hail_proto::auth::ClientId;
    use hail_proto::client::ClientInfo;
    use hail_proto::device::Platform;

    fn config(issuers: &[&str]) -> ClientConfig {
        let auth = AuthConfig {
            client_id: ClientId::Ios,
            client_info: ClientInfo {
                app: "hail-ios".to_owned(),
                version: "1.0.0".to_owned(),
                core: "1.0.0".to_owned(),
                platform: Platform::Ios,
                caps: Vec::new(),
            },
            transport: Transport::Tls,
            callback_pages: CallbackPages {
                success: String::new(),
                failure: String::new(),
            },
            browser_timeout: std::time::Duration::from_secs(1),
            redirect: RedirectMode::Loopback,
        };
        let mut config = ClientConfig::new("/tmp/hail", auth);
        config.direct_push_issuers = issuers.iter().map(|text| (*text).to_owned()).collect();
        config
    }

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn a_client_starts_in_the_foreground_and_sends_no_push_handle_by_default() {
        let config = config(&[]);
        assert_eq!(config.initial_phase, LifecyclePhase::Foreground);
        assert!(!config.allows_direct_push(&url("https://hail.example.org")));
    }

    #[test]
    fn the_issuer_origin_must_match_a_listed_origin_by_scheme_host_and_port() {
        let config = config(&["https://Hail.Example.org", "https://lab.example.org:8443/"]);
        for allowed in [
            "https://hail.example.org",
            "https://HAIL.example.org:443/",
            "https://hail.example.org/tenant",
            "https://lab.example.org:8443",
        ] {
            assert!(config.allows_direct_push(&url(allowed)), "{allowed}");
        }
        for refused in [
            "http://hail.example.org",
            "https://hail.example.org:8443",
            "https://evil.hail.example.org",
            "https://lab.example.org",
        ] {
            assert!(!config.allows_direct_push(&url(refused)), "{refused}");
        }
    }

    #[test]
    fn only_a_bare_origin_can_be_listed() {
        for listed in ["https://hail.example.org", "http://127.0.0.1:8080/"] {
            assert!(ClientConfig::is_push_issuer(listed), "{listed}");
        }
        for unusable in [
            "",
            "hail.example.org",
            "https://hail.example.org/path",
            "https://user@hail.example.org",
            "https://hail.example.org/?q=1",
            "https://hail.example.org/#f",
            "ftp://hail.example.org",
        ] {
            assert!(!ClientConfig::is_push_issuer(unusable), "{unusable}");
        }
        let config = config(&["https://hail.example.org/path"]);
        assert!(!config.allows_direct_push(&url("https://hail.example.org")));
    }
}
