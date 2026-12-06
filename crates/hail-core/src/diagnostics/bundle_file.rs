use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::DiagnosticsError;

pub(super) const WRITE_CHUNK: usize = 256 * 1024;
const WRITE_ACTION: &str = "write the bundle file";

pub(super) trait DurableWrite: Write {
    fn sync(&mut self) -> io::Result<()>;
}

impl DurableWrite for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}

fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "the export was cancelled")
}

fn write_unless_cancelled(
    out: &mut impl DurableWrite,
    bytes: &[u8],
    cancelled: &AtomicBool,
) -> io::Result<()> {
    for chunk in bytes.chunks(WRITE_CHUNK) {
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        out.write_all(chunk)?;
    }
    out.sync()?;
    if cancelled.load(Ordering::Acquire) {
        return Err(cancelled_error());
    }
    Ok(())
}

pub(super) fn write_new(
    path: &Path,
    bytes: &[u8],
    cancelled: &AtomicBool,
) -> Result<(), DiagnosticsError> {
    write_new_through(path, bytes, cancelled, |file| file)
}

pub(super) fn write_new_through<W: DurableWrite>(
    path: &Path,
    bytes: &[u8],
    cancelled: &AtomicBool,
    wrap: impl FnOnce(File) -> W,
) -> Result<(), DiagnosticsError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(DiagnosticsError::Io {
            action: WRITE_ACTION,
            source: cancelled_error(),
        });
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|source| DiagnosticsError::Io {
        action: "create the bundle file",
        source,
    })?;
    let mut out = wrap(file);
    let written = write_unless_cancelled(&mut out, bytes, cancelled);
    drop(out);
    let Err(source) = written else {
        return Ok(());
    };
    match fs::remove_file(path) {
        Ok(()) => Err(DiagnosticsError::Io {
            action: WRITE_ACTION,
            source,
        }),
        Err(cleanup) => Err(DiagnosticsError::PartialBundle {
            path: path.to_owned(),
            source: cleanup,
        }),
    }
}
