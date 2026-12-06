use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use super::DiagnosticsError;
use super::redact::{Redactor, plain_text_and_secrets};
use super::writer::MAX_RECORD_BYTES;

const TAIL_CONTEXT: u64 = MAX_RECORD_BYTES as u64;

pub(super) struct LogRead {
    pub(super) text: Option<String>,
    pub(super) skipped: bool,
    pub(super) truncated: bool,
}

fn io_error(action: &'static str) -> impl FnOnce(io::Error) -> DiagnosticsError {
    move |source| DiagnosticsError::Io { action, source }
}

fn is_same_file(link: &fs::Metadata, opened: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        link.dev() == opened.dev() && link.ino() == opened.ino()
    }
    #[cfg(not(unix))]
    {
        link.len() == opened.len()
    }
}

fn line_after(b: &[u8], at: usize) -> usize {
    b.get(at..)
        .and_then(|rest| rest.iter().position(|byte| *byte == b'\n'))
        .map_or(b.len(), |newline| at + newline + 1)
}

pub(super) fn record_start(text: &str, at: usize) -> usize {
    let b = text.as_bytes();
    let mut start = line_after(b, at);
    while matches!(b.get(start), Some(b' ' | b'\t')) {
        start = line_after(b, start);
    }
    start
}

pub(super) fn clean_tail_start(text: &str, cut: usize, secrets: &[Range<usize>]) -> usize {
    let mut start = record_start(text, cut);
    for secret in secrets {
        if secret.end <= start {
            continue;
        }
        if secret.start >= start {
            break;
        }
        start = record_start(text, secret.end);
    }
    start
}

fn redacted_tail(redactor: &Redactor, raw: &str, keep: u64) -> String {
    let (text, secrets) = plain_text_and_secrets(raw);
    let keep = usize::try_from(keep).unwrap_or(usize::MAX);
    let start = clean_tail_start(&text, text.len().saturating_sub(keep), &secrets);
    redactor.redact(&text[start..])
}

pub(super) fn read_log(
    redactor: &Redactor,
    path: &Path,
    limit: u64,
) -> Result<LogRead, DiagnosticsError> {
    let link = match fs::symlink_metadata(path) {
        Ok(link) => link,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(LogRead {
                text: None,
                skipped: false,
                truncated: false,
            });
        }
        Err(error) => return Err(io_error("inspect a log file")(error)),
    };
    let skipped = LogRead {
        text: None,
        skipped: true,
        truncated: false,
    };
    if !link.file_type().is_file() {
        return Ok(skipped);
    }
    let mut file = File::open(path).map_err(io_error("open a log file"))?;
    let opened = file.metadata().map_err(io_error("inspect a log file"))?;
    if !opened.is_file() || !is_same_file(&link, &opened) {
        return Ok(skipped);
    }
    let truncated = opened.len() > limit;
    let read = if truncated {
        let read = limit.saturating_add(TAIL_CONTEXT).min(opened.len());
        file.seek(SeekFrom::Start(opened.len() - read))
            .map_err(io_error("read a log file"))?;
        read
    } else {
        limit
    };
    let mut raw = Vec::new();
    file.take(read)
        .read_to_end(&mut raw)
        .map_err(io_error("read a log file"))?;
    let lossy = String::from_utf8_lossy(&raw);
    let text = if truncated {
        redacted_tail(redactor, &lossy, limit)
    } else {
        redactor.redact(&lossy)
    };
    Ok(LogRead {
        text: Some(text),
        skipped: false,
        truncated,
    })
}
