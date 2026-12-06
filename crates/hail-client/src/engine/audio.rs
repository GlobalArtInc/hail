use std::sync::Arc;

use hail_core::audio::{AudioRole, AudioRouteSink, RouteError, RouteTarget};
use hail_sip::{AudioDevice, AudioRole as EngineRole, EngineError};

use super::SipPort;

pub(crate) struct EngineAudioSink {
    port: Arc<dyn SipPort>,
}

impl EngineAudioSink {
    pub(crate) fn new(port: Arc<dyn SipPort>) -> EngineAudioSink {
        EngineAudioSink { port }
    }
}

impl AudioRouteSink for EngineAudioSink {
    fn route(&self, role: AudioRole, target: &RouteTarget) -> Result<(), RouteError> {
        let role = match role {
            AudioRole::Capture => EngineRole::Capture,
            AudioRole::Playback => EngineRole::Playback,
            AudioRole::Ring => EngineRole::Ring,
            _ => return Err(RouteError::Rejected),
        };
        let device = match target {
            RouteTarget::SystemDefault => AudioDevice::Default,
            RouteTarget::Device { name } => AudioDevice::Named(name.clone()),
            _ => return Err(RouteError::Rejected),
        };
        match self.port.route_audio(role, &device) {
            Ok(()) => Ok(()),
            Err(EngineError::Busy) => Err(RouteError::Busy),
            Err(EngineError::Stopped) => Err(RouteError::Stopped),
            Err(_) => Err(RouteError::Rejected),
        }
    }
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;
