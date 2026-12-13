use std::sync::Arc;

use hail_core::auth::{BrowserOpenError, BrowserOpener};
use url::Url;

use crate::logs::guarded;

const REASON: &str = "the browser sign-in is not available in the iOS core";
const NOT_STARTED: &str = "the app could not start the web sign-in sheet";
const FAILED: &str = "the app's browser launcher failed";

#[uniffi::export(with_foreign)]
pub trait BrowserLauncher: Send + Sync {
    fn launch(&self, url: String, callback_scheme: String) -> bool;

    fn close(&self, url: String);
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn available(&self) -> bool {
        false
    }

    fn open(&self, _url: &Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError(REASON.to_owned()))
    }
}

pub(crate) struct AppBrowser {
    launcher: Arc<dyn BrowserLauncher>,
    callback_scheme: String,
}

impl AppBrowser {
    pub(crate) fn new(launcher: Arc<dyn BrowserLauncher>, callback_scheme: &str) -> AppBrowser {
        AppBrowser {
            launcher,
            callback_scheme: callback_scheme.to_owned(),
        }
    }
}

impl BrowserOpener for AppBrowser {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        let mut started = false;
        let returned = guarded(|| {
            started = self
                .launcher
                .launch(url.as_str().to_owned(), self.callback_scheme.clone());
        });
        match (returned, started) {
            (true, true) => Ok(()),
            (true, false) => Err(BrowserOpenError(NOT_STARTED.to_owned())),
            (false, _) => Err(BrowserOpenError(FAILED.to_owned())),
        }
    }

    fn close(&self, url: &Url) {
        if !guarded(|| self.launcher.close(url.as_str().to_owned())) {
            tracing::error!("the app's browser launcher failed to close the sign-in sheet");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Recorded {
        answer: bool,
        opened: Mutex<Vec<(String, String)>>,
        closed: Mutex<Vec<String>>,
    }

    impl BrowserLauncher for Recorded {
        fn launch(&self, url: String, callback_scheme: String) -> bool {
            self.opened.lock().unwrap().push((url, callback_scheme));
            self.answer
        }

        fn close(&self, url: String) {
            self.closed.lock().unwrap().push(url);
        }
    }

    struct Panicking;

    impl BrowserLauncher for Panicking {
        fn launch(&self, _url: String, _callback_scheme: String) -> bool {
            panic!("the launcher failed")
        }

        fn close(&self, _url: String) {
            panic!("the launcher failed")
        }
    }

    fn url() -> Url {
        Url::parse("https://hail.example/oauth/authorize?state=s").unwrap()
    }

    #[test]
    fn the_launcher_gets_the_url_and_the_callback_scheme_and_its_answer_decides() {
        for answer in [true, false] {
            let launcher = Arc::new(Recorded {
                answer,
                opened: Mutex::new(Vec::new()),
                closed: Mutex::new(Vec::new()),
            });
            let browser = AppBrowser::new(launcher.clone(), "dev.globalart.hail");
            assert!(browser.available());
            assert_eq!(browser.open(&url()).is_ok(), answer);
            assert_eq!(
                launcher.opened.lock().unwrap().as_slice(),
                [(url().as_str().to_owned(), "dev.globalart.hail".to_owned())]
            );
            browser.close(&url());
            assert_eq!(
                launcher.closed.lock().unwrap().as_slice(),
                [url().as_str().to_owned()]
            );
        }
    }

    #[test]
    fn a_launcher_that_fails_is_a_browser_that_did_not_open() {
        let browser = AppBrowser::new(Arc::new(Panicking), "dev.globalart.hail");
        assert_eq!(
            browser.open(&url()).err(),
            Some(BrowserOpenError(FAILED.to_owned()))
        );
        browser.close(&url());
        assert!(!NoBrowser.available());
    }
}
