use std::mem;
use std::ptr::NonNull;

use hail_sip_sys::ffi;

use super::{EngineCtx, call_is_live};
use crate::engine::CallId;
use crate::error::EngineError;
use crate::event::EngineEvent;

impl EngineCtx {
    pub(super) fn set_mute(&self, call: CallId, muted: bool) -> Result<(), EngineError> {
        let (handle, ua, _) = self.call_target(call)?;
        if !call_is_live(ua, handle) {
            self.forget_call(call);
            return Err(EngineError::UnknownCall);
        }
        let audio = NonNull::new(unsafe { ffi::call_audio(handle.as_ptr()) })
            .ok_or(EngineError::InvalidState)?;
        unsafe { ffi::audio_mute(audio.as_ptr(), muted) };
        let changed = {
            let mut state = self.state.borrow_mut();
            let entry = state.calls.get_mut(&call).ok_or(EngineError::Internal)?;
            mem::replace(&mut entry.muted, muted) != muted
        };
        if changed {
            self.emit(EngineEvent::MuteChanged { call, muted });
        }
        Ok(())
    }
}
