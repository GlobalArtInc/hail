use std::io;
use std::path::PathBuf;

use thiserror::Error;

use crate::audio::AudioError;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database schema version {found} is newer than the supported version {supported}")]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("database does not support write-ahead logging")]
    WalUnavailable,
    #[error("cannot start database worker thread: {0}")]
    Worker(#[source] io::Error),
    #[error("database worker thread panicked")]
    WorkerPanicked,
    #[error("store is closed")]
    Closed,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CoreError {
    #[error("invalid configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("cannot prepare data directory {}: {source}", path.display())]
    DataDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot start async runtime: {0}")]
    Runtime(#[source] io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("invalid setting key")]
    InvalidSettingKey,
    #[error("setting {key} holds a {found} value, not {expected}")]
    SettingTypeMismatch {
        key: String,
        expected: &'static str,
        found: &'static str,
    },
    #[error("setting value is not a finite number")]
    NonFiniteSetting,
    #[error("stored setting {key} is corrupt")]
    CorruptSetting { key: String },
    #[error("core is stopped")]
    Stopped,
    #[error("the system clock is set before 1970")]
    ClockBeforeEpoch,
    #[error("the audio device is not connected or cannot serve this role")]
    UnknownAudioDevice,
    #[error("audio devices are already tracked by another handle")]
    AudioAlreadyStarted,
    #[error(transparent)]
    Audio(#[from] AudioError),
}
