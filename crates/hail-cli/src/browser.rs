use hail_core::auth::{BrowserOpenError, BrowserOpener};
use url::Url;

const REASON: &str = "the browser sign-in is not available in hail-cli";

#[derive(Debug, Clone, Copy, Default)]
pub struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn available(&self) -> bool {
        false
    }

    fn open(&self, _url: &Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError(REASON.to_owned()))
    }
}
