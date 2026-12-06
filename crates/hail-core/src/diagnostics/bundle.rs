use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::DiagnosticsError;
use super::log_read::{read_log, record_start};
use super::redact::Redactor;
use super::sip_trace::SipTraceStatus;
use super::tar;
use super::writer::{LOG_FILE, MAX_LOG_FILE_BYTES, ROTATED_LOG_FILE};
use crate::plain_settings::SettingValue;

pub const MAX_BUNDLE_BYTES: usize = 8 * 1024 * 1024;
const MAX_SETTINGS_BYTES: usize = 1024 * 1024;
const MAX_SETTING_VALUE: usize = 4096;
const MANIFEST_RESERVE: usize = 16 * 1024;
const MAX_LOG_READ: u64 = 2 * MAX_LOG_FILE_BYTES;
const MAX_APP_VERSION: usize = 64;
const WRITE_CHUNK: usize = 256 * 1024;
const FORMAT_VERSION: u32 = 1;
const BUNDLE_EXTENSION: &str = "tar";
const MANIFEST_ENTRY: &str = "hail-diagnostics/manifest.json";
const SETTINGS_ENTRY: &str = "hail-diagnostics/settings.txt";
const LOG_ENTRIES: [(&str, &str); 2] = [
    (LOG_FILE, "hail-diagnostics/logs/hail.log"),
    (ROTATED_LOG_FILE, "hail-diagnostics/logs/hail.log.1"),
];

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct BundleInfo {
    pub app_version: String,
}

impl BundleInfo {
    pub fn new(app_version: impl Into<String>) -> BundleInfo {
        BundleInfo {
            app_version: app_version.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BundleSummary {
    pub path: PathBuf,
    pub bytes: u64,
    pub logs_truncated: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub(super) bundle: usize,
    pub(super) log_read: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            bundle: MAX_BUNDLE_BYTES,
            log_read: MAX_LOG_READ,
        }
    }
}

pub(super) struct BundleInputs<'a> {
    pub(super) redactor: &'a Redactor,
    pub(super) settings: Vec<(String, Option<SettingValue>)>,
    pub(super) sip_trace: SipTraceStatus,
    pub(super) log_dir: &'a Path,
    pub(super) info: &'a BundleInfo,
    pub(super) created: SystemTime,
    pub(super) limits: Limits,
}

pub(super) struct Entry {
    pub(super) name: &'static str,
    pub(super) content: String,
}

fn io_error(action: &'static str) -> impl FnOnce(io::Error) -> DiagnosticsError {
    move |source| DiagnosticsError::Io { action, source }
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

fn app_version(raw: &str) -> &str {
    let valid = !raw.is_empty()
        && raw.len() <= MAX_APP_VERSION
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+' | b'_'));
    if valid { raw } else { "invalid" }
}

fn setting_line(key: &str, value: Option<&SettingValue>) -> String {
    let rendered = match value {
        None => "<corrupt>".to_owned(),
        Some(SettingValue::Text(text)) if text.len() > MAX_SETTING_VALUE => {
            format!("<{} bytes omitted>", text.len())
        }
        Some(SettingValue::Text(text)) => format!("{text:?}"),
        Some(SettingValue::Int(number)) => number.to_string(),
        Some(SettingValue::Float(number)) => number.to_string(),
        Some(SettingValue::Bool(flag)) => flag.to_string(),
    };
    format!("{key} = {rendered}\n")
}

fn settings_text(
    redactor: &Redactor,
    settings: &[(String, Option<SettingValue>)],
) -> Result<String, DiagnosticsError> {
    let text: String = settings
        .iter()
        .map(|(key, value)| setting_line(key, value.as_ref()))
        .collect();
    let text = redactor.redact(&text);
    if text.len() > MAX_SETTINGS_BYTES {
        return Err(DiagnosticsError::TooLarge("settings"));
    }
    Ok(text)
}

fn tail_within(text: String, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut cut = text.len() - limit;
    while !text.is_char_boundary(cut) {
        cut += 1;
    }
    (text[record_start(&text, cut)..].to_owned(), true)
}

fn manifest(inputs: &BundleInputs<'_>, logs: &[&str], skipped: &[&str], truncated: bool) -> String {
    let sip_trace = match inputs.sip_trace {
        SipTraceStatus::Off => json!({ "active": false }),
        SipTraceStatus::On {
            enabled_at,
            expires_at,
        } => json!({
            "active": true,
            "enabled_at_unix": unix_seconds(enabled_at),
            "expires_at_unix": unix_seconds(expires_at),
        }),
    };
    let document = json!({
        "format": FORMAT_VERSION,
        "created_at_unix": unix_seconds(inputs.created),
        "app_version": app_version(&inputs.info.app_version),
        "core_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "os_family": std::env::consts::FAMILY,
        "arch": std::env::consts::ARCH,
        "number_policy": inputs.redactor.number_policy().as_str(),
        "sip_trace": sip_trace,
        "logs": logs,
        "skipped_logs": skipped,
        "logs_truncated": truncated,
    });
    format!("{document:#}\n")
}

pub(super) fn build(inputs: &BundleInputs<'_>) -> Result<(Vec<u8>, bool), DiagnosticsError> {
    let settings = settings_text(inputs.redactor, &inputs.settings)?;
    let mut budget = inputs
        .limits
        .bundle
        .checked_sub(tar::end_size() + MANIFEST_RESERVE + tar::entry_size(settings.len()))
        .ok_or(DiagnosticsError::TooLarge("settings"))?;
    let mut logs = Vec::new();
    let mut skipped = Vec::new();
    let mut truncated = false;
    for (file, entry) in LOG_ENTRIES {
        let read = read_log(
            inputs.redactor,
            &inputs.log_dir.join(file),
            inputs.limits.log_read,
        )?;
        truncated |= read.truncated;
        if read.skipped {
            skipped.push(file);
        }
        let Some(text) = read.text else {
            continue;
        };
        let limit = budget.saturating_sub(tar::BLOCK * 2);
        let (text, cut) = tail_within(text, limit);
        truncated |= cut;
        budget = budget.saturating_sub(tar::entry_size(text.len()));
        logs.push(Entry {
            name: entry,
            content: text,
        });
    }
    logs.reverse();
    let names: Vec<&str> = logs.iter().map(|entry| entry.name).collect();
    let manifest = manifest(inputs, &names, &skipped, truncated);
    if tar::entry_size(manifest.len()) > MANIFEST_RESERVE {
        return Err(DiagnosticsError::TooLarge("manifest"));
    }
    let mut entries = vec![
        Entry {
            name: MANIFEST_ENTRY,
            content: manifest,
        },
        Entry {
            name: SETTINGS_ENTRY,
            content: settings,
        },
    ];
    entries.extend(logs);
    let archive = pack(inputs.redactor, &entries, unix_seconds(inputs.created))?;
    if archive.len() > inputs.limits.bundle {
        return Err(DiagnosticsError::TooLarge("bundle"));
    }
    Ok((archive, truncated))
}

pub(super) fn pack(
    redactor: &Redactor,
    entries: &[Entry],
    mtime: u64,
) -> Result<Vec<u8>, DiagnosticsError> {
    let mut archive = Vec::new();
    for entry in entries {
        if redactor.redact(&entry.content) != entry.content {
            return Err(DiagnosticsError::RedactionUnstable(entry.name));
        }
        tar::append(&mut archive, entry.name, mtime, entry.content.as_bytes());
    }
    tar::finish(&mut archive);
    Ok(archive)
}

pub(super) fn validate_destination(path: &Path) -> Result<(), DiagnosticsError> {
    if !path.is_absolute() {
        return Err(DiagnosticsError::InvalidDestination(
            "the path must be absolute",
        ));
    }
    if path
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(DiagnosticsError::InvalidDestination(
            "the path must not contain .. components",
        ));
    }
    let named_tar = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| Path::new(name).extension())
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(BUNDLE_EXTENSION));
    if !named_tar {
        return Err(DiagnosticsError::InvalidDestination(
            "the file name must end with .tar",
        ));
    }
    let parent = path.parent().ok_or(DiagnosticsError::InvalidDestination(
        "the path has no parent directory",
    ))?;
    let parent_is_dir = fs::metadata(parent)
        .map_err(io_error("inspect the destination directory"))?
        .is_dir();
    if !parent_is_dir {
        return Err(DiagnosticsError::InvalidDestination(
            "the parent is not a directory",
        ));
    }
    Ok(())
}

fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "the export was cancelled")
}

fn write_unless_cancelled(
    file: &mut fs::File,
    bytes: &[u8],
    cancelled: &AtomicBool,
) -> io::Result<()> {
    for chunk in bytes.chunks(WRITE_CHUNK) {
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        file.write_all(chunk)?;
    }
    file.sync_all()?;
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
    if cancelled.load(Ordering::Acquire) {
        return Err(io_error("write the bundle file")(cancelled_error()));
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(io_error("create the bundle file"))?;
    let written = write_unless_cancelled(&mut file, bytes, cancelled);
    drop(file);
    if let Err(source) = written {
        return match fs::remove_file(path) {
            Ok(()) => Err(DiagnosticsError::Io {
                action: "write the bundle file",
                source,
            }),
            Err(cleanup) => Err(DiagnosticsError::PartialBundle {
                path: path.to_owned(),
                source: cleanup,
            }),
        };
    }
    Ok(())
}
