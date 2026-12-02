use std::collections::BTreeMap;
use std::sync::Arc;

use hail_proto::discovery::{AuthMethod, Flow, MethodType};

use super::source::MethodRow;

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("{0}")]
    Invalid(String),
}

pub trait AuthMethodPlugin: Send + Sync {
    fn kind(&self) -> MethodType;

    fn flow(&self) -> Flow;

    fn describe(&self, row: &MethodRow) -> Result<AuthMethod, PluginError>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PasswordPlugin;

impl AuthMethodPlugin for PasswordPlugin {
    fn kind(&self) -> MethodType {
        MethodType::Password
    }

    fn flow(&self) -> Flow {
        Flow::Challenge
    }

    fn describe(&self, row: &MethodRow) -> Result<AuthMethod, PluginError> {
        if row.id.trim().is_empty() {
            return Err(PluginError::Invalid("method id is empty".to_owned()));
        }
        if row.label.trim().is_empty() {
            return Err(PluginError::Invalid("method label is empty".to_owned()));
        }
        Ok(AuthMethod {
            id: row.id.clone(),
            r#type: self.kind(),
            label: row.label.clone(),
            flow: self.flow(),
            spn: None,
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("a plugin for method kind `{0}` is already registered")]
pub struct DuplicateKind(pub String);

#[derive(Clone, Default)]
pub struct PluginRegistry {
    plugins: BTreeMap<String, Arc<dyn AuthMethodPlugin>>,
}

impl PluginRegistry {
    pub fn new() -> PluginRegistry {
        PluginRegistry::default()
    }

    pub fn stage_one() -> PluginRegistry {
        let mut plugins: BTreeMap<String, Arc<dyn AuthMethodPlugin>> = BTreeMap::new();
        let password = Arc::new(PasswordPlugin);
        plugins.insert(password.kind().as_str().to_owned(), password);
        PluginRegistry { plugins }
    }

    pub fn register(&mut self, plugin: Arc<dyn AuthMethodPlugin>) -> Result<(), DuplicateKind> {
        let kind = plugin.kind().as_str().to_owned();
        if self.plugins.contains_key(&kind) {
            return Err(DuplicateKind(kind));
        }
        self.plugins.insert(kind, plugin);
        Ok(())
    }

    pub fn get(&self, kind: &str) -> Option<&Arc<dyn AuthMethodPlugin>> {
        self.plugins.get(kind)
    }
}
