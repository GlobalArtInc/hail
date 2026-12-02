mod cache;
mod document;
mod handler;
mod pg;
mod plugin;
mod source;

use std::sync::Arc;

use crate::config::DiscoveryConfig;

use cache::DocumentCache;

pub use cache::{DOCUMENT_TTL, DiscoveryTiming, FAILURE_TTL, SOURCE_TIMEOUT};
pub use document::{
    AUTHORIZE_PATH, BuildError, CHALLENGE_PATH, REVOKE_PATH, TOKEN_PATH, build_document,
};
pub use handler::{CACHE_CONTROL, DISCOVERY_PATH, discovery};
pub use pg::PgMethodSource;
pub use plugin::{
    AuthMethodPlugin, ChallengeFuture, DuplicateKind, PasswordPlugin, PluginError, PluginRegistry,
};
pub use source::{MethodRow, MethodRows, MethodSource, NoMethods, SourceError, StaticMethods};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DevMode(pub bool);

#[derive(Clone)]
pub struct DiscoveryState {
    pub config: Arc<DiscoveryConfig>,
    pub source: Arc<dyn MethodSource>,
    pub plugins: Arc<PluginRegistry>,
    pub dev_mode: DevMode,
    pub timing: DiscoveryTiming,
    cache: Arc<DocumentCache>,
}

impl DiscoveryState {
    pub fn new(
        config: DiscoveryConfig,
        source: Arc<dyn MethodSource>,
        plugins: PluginRegistry,
        dev_mode: DevMode,
    ) -> DiscoveryState {
        DiscoveryState {
            config: Arc::new(config),
            source,
            plugins: Arc::new(plugins),
            dev_mode,
            timing: DiscoveryTiming::default(),
            cache: Arc::new(DocumentCache::default()),
        }
    }

    pub fn with_timing(mut self, timing: DiscoveryTiming) -> DiscoveryState {
        self.timing = timing;
        self.cache = Arc::new(DocumentCache::default());
        self
    }

    fn cache(&self) -> &DocumentCache {
        &self.cache
    }

    pub fn without_methods(config: DiscoveryConfig) -> DiscoveryState {
        DiscoveryState::new(
            config,
            Arc::new(NoMethods),
            PluginRegistry::stage_one(),
            DevMode::default(),
        )
    }
}
