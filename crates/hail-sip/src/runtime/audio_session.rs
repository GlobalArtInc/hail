use super::EngineCtx;
use crate::error::EngineError;

impl EngineCtx {
    pub(super) fn set_audio_session(&self, active: bool) -> Result<(), EngineError> {
        interrupt_audio_units(!active);
        Ok(())
    }
}

#[cfg(target_os = "ios")]
fn interrupt_audio_units(interrupted: bool) {
    unsafe { hail_sip_sys::ffi::audiosess_interrupt(interrupted) };
}

#[cfg(not(target_os = "ios"))]
fn interrupt_audio_units(_interrupted: bool) {}
