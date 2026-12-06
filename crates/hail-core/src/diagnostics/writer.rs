use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tracing_subscriber::fmt::MakeWriter;
use zeroize::Zeroize;

use super::redact::Redactor;

pub const LOG_FILE: &str = "hail.log";
pub const ROTATED_LOG_FILE: &str = "hail.log.1";
pub const MAX_LOG_FILE_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_RECORD_BYTES: usize = 256 * 1024;
const OVERSIZED_RECORD: &[u8] = b"[RECORD DROPPED: larger than the record limit]\n";

pub trait LogSink: Send + Sync {
    fn write_record(&self, record: &[u8]) -> io::Result<()>;
}

#[derive(Clone)]
pub struct RedactingMakeWriter {
    redactor: Arc<Redactor>,
    sink: Arc<dyn LogSink>,
    failures: Arc<AtomicU64>,
}

impl RedactingMakeWriter {
    pub fn new(redactor: Arc<Redactor>, sink: Arc<dyn LogSink>) -> RedactingMakeWriter {
        RedactingMakeWriter {
            redactor,
            sink,
            failures: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn failed_records(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }
}

impl<'a> MakeWriter<'a> for RedactingMakeWriter {
    type Writer = RecordWriter<'a>;

    fn make_writer(&'a self) -> RecordWriter<'a> {
        RecordWriter {
            owner: self,
            buffer: Vec::new(),
            oversized: false,
        }
    }
}

pub struct RecordWriter<'a> {
    owner: &'a RedactingMakeWriter,
    buffer: Vec<u8>,
    oversized: bool,
}

impl Write for RecordWriter<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.oversized || self.buffer.len() + data.len() > MAX_RECORD_BYTES {
            self.oversized = true;
            self.buffer.zeroize();
        } else {
            self.buffer.extend_from_slice(data);
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for RecordWriter<'_> {
    fn drop(&mut self) {
        let written = if self.oversized {
            self.owner.sink.write_record(OVERSIZED_RECORD)
        } else if self.buffer.is_empty() {
            return;
        } else {
            let record = self.owner.redactor.redact_bytes(&self.buffer);
            self.buffer.zeroize();
            self.owner.sink.write_record(record.as_bytes())
        };
        if written.is_err() {
            self.owner.failures.fetch_add(1, Ordering::Relaxed);
        }
    }
}

struct OpenLog {
    file: File,
    len: u64,
}

pub struct LogFile {
    dir: PathBuf,
    max_bytes: u64,
    current: Mutex<OpenLog>,
}

impl LogFile {
    pub fn open(dir: &Path) -> io::Result<LogFile> {
        LogFile::with_limit(dir, MAX_LOG_FILE_BYTES)
    }

    pub(crate) fn with_limit(dir: &Path, max_bytes: u64) -> io::Result<LogFile> {
        create_private_dir(dir)?;
        let current = open_log(&dir.join(LOG_FILE))?;
        Ok(LogFile {
            dir: dir.to_owned(),
            max_bytes,
            current: Mutex::new(current),
        })
    }

    fn rotate(&self, current: &mut OpenLog) -> io::Result<()> {
        fs::rename(self.dir.join(LOG_FILE), self.dir.join(ROTATED_LOG_FILE))?;
        *current = open_log(&self.dir.join(LOG_FILE))?;
        Ok(())
    }
}

impl LogSink for LogFile {
    fn write_record(&self, record: &[u8]) -> io::Result<()> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let size = u64::try_from(record.len()).unwrap_or(u64::MAX);
        if current.len > 0 && current.len.saturating_add(size) > self.max_bytes {
            self.rotate(&mut current)?;
        }
        current.file.write_all(record)?;
        current.len = current.len.saturating_add(size);
        Ok(())
    }
}

fn open_log(path: &Path) -> io::Result<OpenLog> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    let len = file.metadata()?.len();
    Ok(OpenLog { file, len })
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
