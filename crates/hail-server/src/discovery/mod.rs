mod document;
mod handler;
mod plugin;
mod source;

use std::sync::Arc;

use crate::config::DiscoveryConfig;

pub use document::{BuildError, build_document};
pub use handler::{CACHE_CONTROL, DISCOVERY_PATH, discovery};
pub use plugin::{AuthMethodPlugin, DuplicateKind, PasswordPlugin, PluginError, PluginRegistry};
pub use source::{MethodRow, MethodRows, MethodSource, NoMethods, SourceError, StaticMethods};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DevMode(pub bool);

#[derive(Clone)]
pub struct DiscoveryState {
    pub config: Arc<DiscoveryConfig>,
    pub source: Arc<dyn MethodSource>,
    pub plugins: Arc<PluginRegistry>,
    pub dev_mode: DevMode,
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
        }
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
