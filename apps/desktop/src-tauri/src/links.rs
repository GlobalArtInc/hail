use std::sync::{Arc, Mutex, PoisonError};

use hail_core::uri::{self, Destination, DialTarget};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::error::report;
use crate::windows::{self, MAIN};

pub const DIALER_PREFILL_EVENT: &str = "hail://dialer-prefill";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrefillKind {
    Number,
    Sip,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DialPrefill {
    pub kind: PrefillKind,
    pub target: String,
    pub display: String,
}

impl From<DialTarget> for DialPrefill {
    fn from(target: DialTarget) -> Self {
        let display = target.display().to_owned();
        let (kind, target) = match target.destination() {
            Destination::Number(number) => (PrefillKind::Number, number.clone()),
            Destination::Sip(uri) => (PrefillKind::Sip, uri.clone()),
        };
        DialPrefill {
            kind,
            target,
            display,
        }
    }
}

pub trait PrefillSink {
    fn announce(&self, prefill: &DialPrefill);
}

#[derive(Default)]
pub struct PendingPrefill(Mutex<Option<DialPrefill>>);

pub type SharedPrefill = Arc<PendingPrefill>;

impl PendingPrefill {
    fn offer(&self, prefill: DialPrefill) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(prefill);
    }

    pub fn take(&self) -> Option<DialPrefill> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

pub fn receive<'a>(
    links: impl IntoIterator<Item = &'a str>,
    pending: &PendingPrefill,
    sink: &dyn PrefillSink,
) -> Option<DialPrefill> {
    let mut latest = None;
    for link in links {
        match uri::parse(link) {
            Ok(target) => latest = Some(DialPrefill::from(target)),
            Err(error) => report("dial link rejected", &error),
        }
    }
    let prefill = latest?;
    pending.offer(prefill.clone());
    sink.announce(&prefill);
    Some(prefill)
}

struct TauriPrefill<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> PrefillSink for TauriPrefill<R> {
    fn announce(&self, prefill: &DialPrefill) {
        windows::show_main(&self.app);
        if let Err(error) = self.app.emit_to(MAIN, DIALER_PREFILL_EVENT, prefill) {
            report("dial link delivery failed", &error);
        }
    }
}

pub fn open<'a, R: Runtime>(app: &AppHandle<R>, links: impl IntoIterator<Item = &'a str>) {
    let Some(pending) = app.try_state::<SharedPrefill>() else {
        report("dial link", &"the app state is missing");
        return;
    };
    receive(links, &pending, &TauriPrefill { app: app.clone() });
}

fn link_arguments(argv: &[String]) -> Vec<&str> {
    argv.iter()
        .skip(1)
        .map(String::as_str)
        .filter(|argument| uri::has_supported_scheme(argument))
        .collect()
}

pub fn open_arguments<R: Runtime>(app: &AppHandle<R>, argv: &[String]) {
    let links = link_arguments(argv);
    if !links.is_empty() {
        open(app, links);
    }
}

#[cfg(test)]
mod tests;
