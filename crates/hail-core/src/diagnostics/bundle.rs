use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::DiagnosticsError;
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

struct LogRead {
    text: Option<String>,
    skipped: bool,
    truncated: bool,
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

fn after_partial_line(text: &str) -> &str {
    let mut rest = match text.find('\n') {
        Some(newline) => &text[newline + 1..],
        None => "",
    };
    while rest.starts_with([' ', '\t']) {
        rest = match rest.find('\n') {
            Some(newline) => &rest[newline + 1..],
            None => "",
        };
    }
    rest
}

fn read_log(redactor: &Redactor, path: &Path, limit: u64) -> Result<LogRead, DiagnosticsError> {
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
    if truncated {
        file.seek(SeekFrom::Start(opened.len() - limit))
            .map_err(io_error("read a log file"))?;
    }
    let mut raw = Vec::new();
    file.take(limit)
        .read_to_end(&mut raw)
        .map_err(io_error("read a log file"))?;
    let lossy = String::from_utf8_lossy(&raw);
    let whole = if truncated {
        after_partial_line(&lossy)
    } else {
        &lossy
    };
    let text = redactor.redact(whole);
    Ok(LogRead {
        text: Some(text),
        skipped: false,
        truncated,
    })
}

fn tail_within(text: String, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut cut = text.len() - limit;
    while !text.is_char_boundary(cut) {
        cut += 1;
    }
    (after_partial_line(&text[cut..]).to_owned(), true)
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

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), DiagnosticsError> {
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
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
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
