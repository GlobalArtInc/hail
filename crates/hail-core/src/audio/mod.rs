#[cfg(target_os = "macos")]
mod coreaudio;
mod manager;
mod resolve;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use thiserror::Error;

pub use manager::AudioDevices;
pub(crate) use manager::AudioSlot;

pub const MAX_DEVICES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AudioDeviceId(String);

impl AudioDeviceId {
    pub fn new(id: impl Into<String>) -> AudioDeviceId {
        AudioDeviceId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AudioDeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum AudioRole {
    Capture,
    Playback,
    Ring,
}

impl AudioRole {
    pub const ALL: [AudioRole; 3] = [AudioRole::Capture, AudioRole::Playback, AudioRole::Ring];

    pub fn uses_input(self) -> bool {
        self == AudioRole::Capture
    }

    pub(crate) fn index(self) -> usize {
        match self {
            AudioRole::Capture => 0,
            AudioRole::Playback => 1,
            AudioRole::Ring => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: AudioDeviceId,
    pub name: String,
    pub input: bool,
    pub output: bool,
}

impl DeviceInfo {
    pub(crate) fn serves(&self, role: AudioRole) -> bool {
        if role.uses_input() {
            self.input
        } else {
            self.output
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceList {
    pub devices: Vec<DeviceInfo>,
    pub default_input: Option<AudioDeviceId>,
    pub default_output: Option<AudioDeviceId>,
}

impl DeviceList {
    pub(crate) fn sanitized(mut self) -> DeviceList {
        let mut seen = BTreeSet::new();
        self.devices.retain(|device| {
            !device.id.as_str().is_empty()
                && !device.name.is_empty()
                && (device.input || device.output)
                && seen.insert(device.id.clone())
        });
        self.devices.truncate(MAX_DEVICES);
        let default_input = self.default_for(self.default_input.as_ref(), AudioRole::Capture);
        let default_output = self.default_for(self.default_output.as_ref(), AudioRole::Playback);
        DeviceList {
            default_input,
            default_output,
            devices: self.devices,
        }
    }

    fn default_for(&self, id: Option<&AudioDeviceId>, role: AudioRole) -> Option<AudioDeviceId> {
        let id = id?;
        self.devices
            .iter()
            .any(|device| &device.id == id && device.serves(role))
            .then(|| id.clone())
    }

    pub(crate) fn default_device(&self, role: AudioRole) -> Option<&AudioDeviceId> {
        if role.uses_input() {
            self.default_input.as_ref()
        } else {
            self.default_output.as_ref()
        }
    }

    pub(crate) fn find(&self, id: &AudioDeviceId, role: AudioRole) -> Option<&DeviceInfo> {
        self.devices
            .iter()
            .find(|device| &device.id == id && device.serves(role))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum DeviceChoice {
    #[default]
    SystemDefault,
    Device(AudioDeviceId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteTarget {
    SystemDefault,
    Device { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteError {
    Busy,
    Stopped,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum AudioError {
    #[error("audio devices are not supported on this platform")]
    Unsupported,
    #[error("{operation} failed with status {status}")]
    Platform {
        operation: &'static str,
        status: i32,
    },
    #[error("the audio device backend panicked")]
    BackendPanicked,
}

pub type HotPlug = Arc<dyn Fn() + Send + Sync>;

pub struct DeviceWatch {
    _registration: Box<dyn Send + Sync>,
}

impl DeviceWatch {
    pub fn new(registration: impl Send + Sync + 'static) -> DeviceWatch {
        DeviceWatch {
            _registration: Box::new(registration),
        }
    }
}

impl fmt::Debug for DeviceWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceWatch")
    }
}

pub trait AudioBackend: Send + Sync + 'static {
    fn devices(&self) -> Result<DeviceList, AudioError>;

    fn watch(&self, changed: HotPlug) -> Result<DeviceWatch, AudioError>;
}

pub trait AudioRouteSink: Send + Sync + 'static {
    fn route(&self, role: AudioRole, target: &RouteTarget) -> Result<(), RouteError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedDevice {
    pub id: AudioDeviceId,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoleState {
    pub choice: DeviceChoice,
    pub active: Option<AudioDeviceId>,
    pub fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct AudioSnapshot {
    pub available: bool,
    pub error: Option<AudioError>,
    pub inputs: Vec<ListedDevice>,
    pub outputs: Vec<ListedDevice>,
    pub capture: RoleState,
    pub playback: RoleState,
    pub ring: RoleState,
}

impl AudioSnapshot {
    pub fn role(&self, role: AudioRole) -> &RoleState {
        match role {
            AudioRole::Capture => &self.capture,
            AudioRole::Playback => &self.playback,
            AudioRole::Ring => &self.ring,
        }
    }
}

#[cfg(target_os = "macos")]
pub fn platform_backend() -> Result<Arc<dyn AudioBackend>, AudioError> {
    Ok(Arc::new(coreaudio::CoreAudioBackend))
}

#[cfg(not(target_os = "macos"))]
pub fn platform_backend() -> Result<Arc<dyn AudioBackend>, AudioError> {
    Err(AudioError::Unsupported)
}
