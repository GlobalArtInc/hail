use std::io::{self, Write};
use std::sync::Arc;

use hail_core::diagnostics::{LogSink, RedactingMakeWriter, Redactor};
use tracing::Level;

struct Stderr;

impl LogSink for Stderr {
    fn write_record(&self, record: &[u8]) -> io::Result<()> {
        io::stderr().lock().write_all(record)
    }
}

pub fn init() {
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_writer(RedactingMakeWriter::new(
            Arc::new(Redactor::default()),
            Arc::new(Stderr),
        ))
        .finish();
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        eprintln!("hail-cli: logging was set up twice");
    }
}
