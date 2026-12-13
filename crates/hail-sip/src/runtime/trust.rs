use std::ptr::NonNull;

use hail_sip_sys::ffi;

use super::EngineCtx;
use crate::config::TlsTrust;
use crate::error::EngineError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verifier {
    Anchors,
    Platform,
}

impl Verifier {
    pub(crate) fn for_trust(trust: &TlsTrust, platform_roots: bool) -> Verifier {
        match trust {
            TlsTrust::SystemRoots if platform_roots => Verifier::Platform,
            TlsTrust::SystemRoots | TlsTrust::CaFiles(_) => Verifier::Anchors,
        }
    }

    pub(crate) fn at_start(
        self,
        context: Option<NonNull<ffi::Tls>>,
    ) -> Result<Option<NonNull<ffi::Tls>>, EngineError> {
        match (self, context) {
            (_, Some(context)) => Ok(Some(context)),
            (Verifier::Platform, None) => Ok(None),
            (Verifier::Anchors, None) => {
                Err(EngineError::TlsTrust("the TLS transport is not available"))
            }
        }
    }

    pub(crate) fn after_rebuild(
        self,
        context: Option<NonNull<ffi::Tls>>,
    ) -> Option<NonNull<ffi::Tls>> {
        match self {
            Verifier::Platform => context,
            Verifier::Anchors => None,
        }
    }
}

impl EngineCtx {
    pub(super) fn refresh_verifier(&self) -> Result<(), EngineError> {
        let verifier = self.verifier.get();
        match verifier.and_then(|verifier| verifier.after_rebuild(current_tls())) {
            Some(context) => install_platform(context),
            None => Ok(()),
        }
    }
}

pub(super) fn current_tls() -> Option<NonNull<ffi::Tls>> {
    NonNull::new(unsafe { ffi::uag_tls() })
}

#[cfg(target_os = "ios")]
pub(super) fn install_platform(context: NonNull<ffi::Tls>) -> Result<(), EngineError> {
    unsafe { crate::apple_trust::install(context.as_ptr()) }
}

#[cfg(not(target_os = "ios"))]
pub(super) fn install_platform(_context: NonNull<ffi::Tls>) -> Result<(), EngineError> {
    Err(EngineError::TlsTrust(
        "the platform verifier is not available on this OS",
    ))
}
