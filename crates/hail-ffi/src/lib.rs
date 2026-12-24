mod browser;
mod core;
mod diagnostics;
mod error;
mod listener;
mod logs;
mod request;
mod settings;

pub use crate::browser::BrowserLauncher;
pub use crate::core::{HailCore, core_version, start_core};
pub use crate::error::CoreError;
pub use crate::listener::StateListener;
pub use crate::logs::LogWriter;
pub use crate::settings::CoreSettings;

uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod android;
