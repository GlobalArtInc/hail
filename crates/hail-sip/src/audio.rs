use std::ffi::{CStr, CString, c_int};
use std::path::Path;

use hail_sip_sys::ffi;

use crate::config::{AudioConfig, audio_path};
use crate::error::EngineError;
#[cfg(not(target_os = "ios"))]
use crate::error::Limit;

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
const DEFAULT_DEVICE: &CStr = c"default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum AudioRole {
    Capture,
    Playback,
    Ring,
}

impl AudioRole {
    pub(crate) fn config_role(self) -> c_int {
        match self {
            AudioRole::Capture => ffi::AUDIO_ROLE_SOURCE,
            AudioRole::Playback => ffi::AUDIO_ROLE_PLAYER,
            AudioRole::Ring => ffi::AUDIO_ROLE_ALERT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AudioDevice {
    Default,
    Named(String),
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedAudio {
    files: bool,
    module: CString,
    capture_default: CString,
    playback_default: CString,
}

impl PreparedAudio {
    pub(crate) fn new(audio: &AudioConfig) -> Result<PreparedAudio, EngineError> {
        match audio {
            AudioConfig::Platform => platform(),
            AudioConfig::Files { source, sink } => Ok(PreparedAudio {
                files: true,
                module: c"aufile".to_owned(),
                capture_default: file_name(source)?,
                playback_default: file_name(sink)?,
            }),
        }
    }

    pub(crate) fn module(&self) -> &CStr {
        &self.module
    }

    pub(crate) fn default_device(&self, role: AudioRole) -> &CStr {
        match role {
            AudioRole::Capture => &self.capture_default,
            AudioRole::Playback | AudioRole::Ring => &self.playback_default,
        }
    }

    pub(crate) fn device(
        &self,
        role: AudioRole,
        device: &AudioDevice,
    ) -> Result<CString, EngineError> {
        let name = match device {
            AudioDevice::Default => return Ok(self.default_device(role).to_owned()),
            AudioDevice::Named(name) => name,
        };
        if self.files {
            file_name(Path::new(name))
        } else {
            platform_name(name)
        }
    }
}

#[cfg(target_os = "macos")]
fn platform() -> Result<PreparedAudio, EngineError> {
    Ok(PreparedAudio {
        files: false,
        module: c"coreaudio".to_owned(),
        capture_default: DEFAULT_DEVICE.to_owned(),
        playback_default: DEFAULT_DEVICE.to_owned(),
    })
}

#[cfg(target_os = "ios")]
fn platform() -> Result<PreparedAudio, EngineError> {
    Ok(PreparedAudio {
        files: false,
        module: c"audiounit".to_owned(),
        capture_default: DEFAULT_DEVICE.to_owned(),
        playback_default: DEFAULT_DEVICE.to_owned(),
    })
}

#[cfg(target_os = "android")]
fn platform() -> Result<PreparedAudio, EngineError> {
    Ok(PreparedAudio {
        files: false,
        module: c"aaudio".to_owned(),
        capture_default: DEFAULT_DEVICE.to_owned(),
        playback_default: DEFAULT_DEVICE.to_owned(),
    })
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
fn platform() -> Result<PreparedAudio, EngineError> {
    Err(EngineError::Unsupported(
        "no platform audio driver is built for this OS; use file audio",
    ))
}

#[cfg(target_os = "ios")]
fn platform_name(_name: &str) -> Result<CString, EngineError> {
    Err(EngineError::Unsupported(
        "only the default audio device is available on iOS",
    ))
}

#[cfg(not(target_os = "ios"))]
fn platform_name(name: &str) -> Result<CString, EngineError> {
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(EngineError::InvalidArgument(
            "audio device name must be non-empty text without control characters",
        ));
    }
    if name.len() >= ffi::AUDIO_DEVICE_SIZE {
        return Err(EngineError::LimitExceeded(Limit::FieldLength));
    }
    CString::new(name).map_err(|_| EngineError::Internal)
}

fn file_name(path: &Path) -> Result<CString, EngineError> {
    let text = audio_path(path)?;
    CString::new(text).map_err(|_| EngineError::Internal)
}
