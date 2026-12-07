use std::io::{self, Write};
use std::sync::Arc;

use hail_core::diagnostics::{LogSink, RedactingMakeWriter, Redactor};
use tracing::{Level, Subscriber};

struct Stderr;

impl LogSink for Stderr {
    fn write_record(&self, record: &[u8]) -> io::Result<()> {
        io::stderr().lock().write_all(record)
    }
}

fn subscriber(sink: Arc<dyn LogSink>) -> impl Subscriber + Send + Sync + 'static {
    tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_writer(RedactingMakeWriter::new(
            Arc::new(Redactor::default()),
            sink,
        ))
        .finish()
}

pub fn init() {
    if tracing::subscriber::set_global_default(subscriber(Arc::new(Stderr))).is_err() {
        eprintln!("hail-desktop: logging was set up twice");
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use hail_core::diagnostics::LogSink;

    use super::subscriber;
    use crate::error::report;

    #[derive(Default)]
    struct Memory(Mutex<Vec<u8>>);

    impl LogSink for Memory {
        fn write_record(&self, record: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().extend_from_slice(record);
            Ok(())
        }
    }

    #[test]
    fn reports_go_through_the_redacting_writer() {
        let sink = Arc::new(Memory::default());
        tracing::subscriber::with_default(
            subscriber(Arc::clone(&sink) as Arc<dyn LogSink>),
            || {
                report(
                    "sign-in callback",
                    &"https://hail.example/cb?code=XyZ123secret&state=abc",
                );
                tracing::debug!("debug records stay out of the log");
            },
        );
        let logged = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(logged.contains("sign-in callback"), "{logged:?}");
        assert!(!logged.contains("XyZ123secret"), "{logged:?}");
        assert!(!logged.contains("debug records"), "{logged:?}");
    }
}
