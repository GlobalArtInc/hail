use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::ptr::NonNull;

use hail_sip_sys::ffi;

use super::{EngineCtx, Phase, call_is_live};
use crate::audio::{AudioRole, PreparedAudio};
use crate::engine::CallId;
use crate::error::EngineError;
use crate::event::EngineEvent;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct AudioFallback {
    capture: bool,
    playback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Applied,
    Default,
    Failed,
}

struct Current {
    capture: CString,
    playback: CString,
    ring: CString,
}

pub(super) struct AudioRoutes {
    prepared: PreparedAudio,
    current: RefCell<Current>,
}

impl AudioRoutes {
    pub(super) fn new(prepared: PreparedAudio) -> AudioRoutes {
        let current = Current {
            capture: prepared.default_device(AudioRole::Capture).to_owned(),
            playback: prepared.default_device(AudioRole::Playback).to_owned(),
            ring: prepared.default_device(AudioRole::Ring).to_owned(),
        };
        AudioRoutes {
            prepared,
            current: RefCell::new(current),
        }
    }

    fn store(&self, role: AudioRole, device: &CStr) {
        let mut current = self.current.borrow_mut();
        let slot = match role {
            AudioRole::Capture => &mut current.capture,
            AudioRole::Playback => &mut current.playback,
            AudioRole::Ring => &mut current.ring,
        };
        *slot = device.to_owned();
    }

    fn device(&self, role: AudioRole, fallback: AudioFallback) -> CString {
        let current = self.current.borrow();
        match role {
            AudioRole::Capture if fallback.capture => self.default_device(role).to_owned(),
            AudioRole::Playback if fallback.playback => self.default_device(role).to_owned(),
            AudioRole::Capture => current.capture.clone(),
            AudioRole::Playback => current.playback.clone(),
            AudioRole::Ring => current.ring.clone(),
        }
    }

    fn module(&self) -> &CStr {
        self.prepared.module()
    }

    fn opens(&self, role: AudioRole, device: &CStr) -> bool {
        let code = unsafe {
            ffi::hail_sip_audio_probe(role.config_role(), self.module().as_ptr(), device.as_ptr())
        };
        code == 0
    }

    fn default_device(&self, role: AudioRole) -> &CStr {
        self.prepared.default_device(role)
    }
}

impl EngineCtx {
    pub(super) fn set_audio_device(
        &self,
        role: AudioRole,
        device: &CStr,
    ) -> Result<(), EngineError> {
        let code = unsafe {
            ffi::hail_sip_audio_config_set(
                role.config_role(),
                self.audio.module().as_ptr(),
                device.as_ptr(),
            )
        };
        if code != 0 {
            return Err(EngineError::Internal);
        }
        self.audio.store(role, device);
        if role == AudioRole::Ring {
            return Ok(());
        }
        for (call, handle) in self.audio_calls() {
            self.route_call(call, handle, role);
        }
        Ok(())
    }

    pub(super) fn before_remote_media(&self, handle: NonNull<ffi::Call>) {
        let call = {
            let state = self.state.borrow();
            let Some(call) = state.call_by_ptr(handle) else {
                return;
            };
            if state
                .calls
                .get(&call)
                .is_none_or(|entry| entry.phase == Phase::Incoming)
            {
                return;
            }
            call
        };
        self.before_media(call, handle);
    }

    pub(super) fn before_media(&self, call: CallId, handle: NonNull<ffi::Call>) {
        let Some(audio) = NonNull::new(unsafe { ffi::call_audio(handle.as_ptr()) }) else {
            return;
        };
        if unsafe { ffi::audio_started(audio.as_ptr()) } {
            return;
        }
        let media = unsafe { ffi::stream_sdpmedia(ffi::audio_strm(audio.as_ptr())) };
        if media.is_null() {
            return;
        }
        let direction = unsafe { ffi::sdp_media_dir(media) };
        let Some(mut fallback) = self
            .state
            .borrow()
            .calls
            .get(&call)
            .map(|entry| entry.audio_fallback)
        else {
            return;
        };
        let mut failed = Vec::new();
        for (role, used) in [
            (AudioRole::Capture, direction & ffi::SDP_SENDONLY != 0),
            (AudioRole::Playback, direction & ffi::SDP_RECVONLY != 0),
        ] {
            let device = self.audio.device(role, fallback);
            if !used || device.as_c_str() == self.audio.default_device(role) {
                continue;
            }
            if self.audio.opens(role, &device) {
                continue;
            }
            match role {
                AudioRole::Capture => fallback.capture = true,
                AudioRole::Playback => fallback.playback = true,
                AudioRole::Ring => {}
            }
            failed.push(role);
        }
        if failed.is_empty() {
            return;
        }
        let src = self.audio.device(AudioRole::Capture, fallback);
        let play = self.audio.device(AudioRole::Playback, fallback);
        let code =
            unsafe { ffi::audio_set_devicename(audio.as_ptr(), src.as_ptr(), play.as_ptr()) };
        if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
            entry.audio_fallback = fallback;
        }
        for role in failed {
            self.emit(EngineEvent::AudioDeviceFailed {
                call,
                role,
                using_default: code == 0,
            });
        }
    }

    fn audio_calls(&self) -> Vec<(CallId, NonNull<ffi::Call>)> {
        let state = self.state.borrow();
        state
            .calls
            .iter()
            .filter_map(|(call, entry)| {
                let ua = state.accounts.get(&entry.account)?.ua;
                call_is_live(ua, entry.call).then_some((*call, entry.call))
            })
            .collect()
    }

    fn route_call(&self, call: CallId, handle: NonNull<ffi::Call>, role: AudioRole) {
        let Some(audio) = NonNull::new(unsafe { ffi::call_audio(handle.as_ptr()) }) else {
            return;
        };
        let fallback = self
            .state
            .borrow()
            .calls
            .get(&call)
            .map(|entry| entry.audio_fallback)
            .unwrap_or_default();
        let wanted = self.audio.device(role, AudioFallback::default());
        let outcome = match role {
            AudioRole::Playback => self.apply_player(audio, &wanted),
            AudioRole::Capture => {
                let play = self.audio.device(AudioRole::Playback, fallback);
                self.apply_source(audio, &wanted, &play)
            }
            AudioRole::Ring => return,
        };
        if let Some(entry) = self.state.borrow_mut().calls.get_mut(&call) {
            let failed = outcome != Outcome::Applied;
            match role {
                AudioRole::Capture => entry.audio_fallback.capture = failed,
                AudioRole::Playback => entry.audio_fallback.playback = failed,
                AudioRole::Ring => {}
            }
        }
        if outcome != Outcome::Applied {
            self.emit(EngineEvent::AudioDeviceFailed {
                call,
                role,
                using_default: outcome == Outcome::Default,
            });
        }
    }

    fn apply_player(&self, audio: NonNull<ffi::Audio>, wanted: &CStr) -> Outcome {
        let module = self.audio.module();
        let set = |device: &CStr| unsafe {
            ffi::audio_set_player(audio.as_ptr(), module.as_ptr(), device.as_ptr()) == 0
        };
        if set(wanted) {
            return Outcome::Applied;
        }
        let default = self.audio.default_device(AudioRole::Playback);
        if wanted != default && set(default) {
            Outcome::Default
        } else {
            Outcome::Failed
        }
    }

    fn apply_source(&self, audio: NonNull<ffi::Audio>, wanted: &CStr, play: &CStr) -> Outcome {
        if !transmitting(audio) {
            let code = unsafe {
                ffi::audio_set_devicename(audio.as_ptr(), wanted.as_ptr(), play.as_ptr())
            };
            return if code == 0 {
                Outcome::Applied
            } else {
                Outcome::Failed
            };
        }
        let module = self.audio.module();
        let set = |device: &CStr| unsafe {
            ffi::audio_set_source(audio.as_ptr(), module.as_ptr(), device.as_ptr()) == 0
        };
        if set(wanted) {
            return Outcome::Applied;
        }
        let default = self.audio.default_device(AudioRole::Capture);
        if wanted != default && set(default) {
            Outcome::Default
        } else {
            Outcome::Failed
        }
    }
}

fn transmitting(audio: NonNull<ffi::Audio>) -> bool {
    if !unsafe { ffi::audio_started(audio.as_ptr()) } {
        return false;
    }
    let media = unsafe { ffi::stream_sdpmedia(ffi::audio_strm(audio.as_ptr())) };
    !media.is_null() && unsafe { ffi::sdp_media_dir(media) } & ffi::SDP_SENDONLY != 0
}

#[cfg(test)]
pub(crate) fn configured(role: AudioRole) -> (String, String) {
    let read = |device: bool| {
        let text = unsafe { ffi::hail_sip_audio_config_get(role.config_role(), device) };
        assert!(!text.is_null(), "the shim knows every audio role");
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    };
    (read(false), read(true))
}
