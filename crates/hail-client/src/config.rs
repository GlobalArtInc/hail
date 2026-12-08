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

use crate::engine::{StartEngine, start_sip_engine};

pub type OpenSecretStore =
    Arc<dyn Fn(SecretStoreChoice) -> (Arc<dyn SecretStore>, Backend) + Send + Sync>;
pub type OpenAudio = Arc<dyn Fn() -> Result<Arc<dyn AudioBackend>, AudioError> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub data_dir: PathBuf,
    pub secret_store: SecretStoreChoice,
    pub auth: AuthConfig,
    pub engine: EngineConfig,
    pub provisioning: ProvisioningConfig,
    pub manual: ManualConfig,
    pub network: WatchSettings,
}

impl ClientConfig {
    pub fn new(data_dir: impl Into<PathBuf>, auth: AuthConfig) -> ClientConfig {
        ClientConfig {
            data_dir: data_dir.into(),
            secret_store: SecretStoreChoice::Auto,
            auth,
            engine: EngineConfig::default(),
            provisioning: ProvisioningConfig::default(),
            manual: ManualConfig::default(),
            network: WatchSettings::default(),
        }
    }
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
