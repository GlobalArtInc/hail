use std::io::IsTerminal;

use tracing_subscriber::fmt;

use crate::config::{LogConfig, LogFormat};

pub fn init(config: &LogConfig) {
    let builder = fmt()
        .with_max_level(config.level)
        .with_writer(std::io::stdout);
    match config.format {
        LogFormat::Json => builder.json().with_current_span(false).init(),
        LogFormat::Text => builder.with_ansi(std::io::stdout().is_terminal()).init(),
    }
}
