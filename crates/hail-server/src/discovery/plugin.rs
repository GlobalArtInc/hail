use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use hail_proto::discovery::{AuthMethod, Flow, MethodType};

use super::source::MethodRow;
use crate::signin::{self, PASSWORD_STEPS, SigninError, StepAttempt, StepResult, StepSpec};

pub type ChallengeFuture<'a> =
    Pin<Box<dyn Future<Output = Result<StepResult, SigninError>> + Send + 'a>>;

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("{0}")]
    Invalid(String),
}

pub trait AuthMethodPlugin: Send + Sync {
    fn kind(&self) -> MethodType;

    fn flow(&self) -> Flow;

    fn describe(&self, row: &MethodRow) -> Result<AuthMethod, PluginError>;

    fn steps(&self) -> &'static [StepSpec] {
        &[]
    }

    fn challenge<'a>(&'a self, _attempt: StepAttempt<'a>) -> ChallengeFuture<'a> {
        Box::pin(std::future::ready(Err(SigninError::Unsupported)))
    }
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

    fn steps(&self) -> &'static [StepSpec] {
        &PASSWORD_STEPS
    }

    fn challenge<'a>(&'a self, attempt: StepAttempt<'a>) -> ChallengeFuture<'a> {
        Box::pin(signin::password_challenge(attempt))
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

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn AuthMethodPlugin>> {
        self.plugins.values()
    }
}
