mod bundle;
mod redact;
mod sip_trace;
mod stats;
mod tar;
mod writer;

#[cfg(test)]
mod bundle_tests;
#[cfg(test)]
mod sip_trace_tests;
#[cfg(test)]
mod writer_tests;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use thiserror::Error;

pub use bundle::{BundleInfo, BundleSummary, MAX_BUNDLE_BYTES};
pub use redact::{NumberPolicy, REDACTED, Redactor};
pub use sip_trace::{SIP_TRACE_TARGET, SIP_TRACE_TTL, SipDirection, SipTrace, SipTraceStatus};
pub use stats::{CallStats, MediaEncryption, MediaPath, SignallingSecurity};
pub use writer::{
    LOG_FILE, LogFile, LogSink, MAX_LOG_FILE_BYTES, MAX_RECORD_BYTES, ROTATED_LOG_FILE,
    RecordWriter, RedactingMakeWriter,
};

use crate::auth::Clock;
use crate::error::CoreError;
use crate::plain_settings::PlainSettings;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DiagnosticsError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error("invalid bundle destination: {0}")]
    InvalidDestination(&'static str),
    #[error("cannot {action}: {source}")]
    Io {
        action: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("cannot remove the partial bundle at {}: {source}", path.display())]
    PartialBundle {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the diagnostics {0} is larger than the bundle allows")]
    TooLarge(&'static str),
    #[error("the bundle entry {0} did not pass redaction")]
    RedactionUnstable(&'static str),
}

struct Inner {
    redactor: Arc<Redactor>,
    sip_trace: SipTrace,
    settings: PlainSettings,
    clock: Arc<dyn Clock>,
    log_dir: PathBuf,
    log_file: Mutex<Option<Arc<LogFile>>>,
}

#[derive(Clone)]
pub struct Diagnostics {
    inner: Arc<Inner>,
}

impl Diagnostics {
    pub(crate) fn new(
        log_dir: PathBuf,
        settings: PlainSettings,
        clock: Arc<dyn Clock>,
    ) -> Diagnostics {
        Diagnostics {
            inner: Arc::new(Inner {
                redactor: Arc::new(Redactor::default()),
                sip_trace: SipTrace::new(settings.clone(), Arc::clone(&clock)),
                settings,
                clock,
                log_dir,
                log_file: Mutex::new(None),
            }),
        }
    }

    pub fn redactor(&self) -> Arc<Redactor> {
        Arc::clone(&self.inner.redactor)
    }

    pub fn sip_trace(&self) -> SipTrace {
        self.inner.sip_trace.clone()
    }

    pub fn log_dir(&self) -> &Path {
        &self.inner.log_dir
    }

    pub fn open_log_writer(&self) -> Result<RedactingMakeWriter, DiagnosticsError> {
        let mut slot = self
            .inner
            .log_file
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let sink = match slot.as_ref() {
            Some(sink) => Arc::clone(sink),
            None => {
                let opened =
                    LogFile::open(&self.inner.log_dir).map_err(|source| DiagnosticsError::Io {
                        action: "open the log file",
                        source,
                    })?;
                Arc::clone(slot.insert(Arc::new(opened)))
            }
        };
        Ok(RedactingMakeWriter::new(self.redactor(), sink))
    }

    pub async fn export_bundle(
        &self,
        info: &BundleInfo,
        destination: &Path,
    ) -> Result<BundleSummary, DiagnosticsError> {
        bundle::validate_destination(destination)?;
        let settings = self.inner.settings.snapshot().await?;
        let sip_trace = self.inner.sip_trace.status();
        let created = self.inner.clock.wall();
        let inner = Arc::clone(&self.inner);
        let info = info.clone();
        let destination = destination.to_owned();
        tokio::task::spawn_blocking(move || {
            let inputs = bundle::BundleInputs {
                redactor: &inner.redactor,
                settings,
                sip_trace,
                log_dir: &inner.log_dir,
                info: &info,
                created,
                limits: bundle::Limits::default(),
            };
            let (archive, logs_truncated) = bundle::build(&inputs)?;
            bundle::write_new(&destination, &archive)?;
            Ok(BundleSummary {
                path: destination,
                bytes: archive.len() as u64,
                logs_truncated,
            })
        })
        .await
        .map_err(|_| DiagnosticsError::Io {
            action: "build the bundle",
            source: io::Error::other("the export task stopped"),
        })?
    }
}
