use std::sync::Arc;

use hail_client::wire::{CallPhaseWire, CallWire, WireState};
use serde::Serialize;
use tauri::{AppHandle, Runtime};
use tokio::sync::watch;

use crate::error::report;
use crate::windows;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IncomingCallWire {
    pub call_id: String,
    pub name: Option<String>,
    pub number: String,
    pub account_label: String,
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IncomingMessage {
    Incoming {
        rev: u64,
        calls: Vec<IncomingCallWire>,
    },
}

pub type Derive = fn(&WireState) -> Vec<IncomingCallWire>;

pub fn ringing(state: &WireState) -> Vec<IncomingCallWire> {
    state
        .calls
        .iter()
        .filter(|call| call.phase == CallPhaseWire::Incoming && !call.ending)
        .map(|call| incoming_call(state, call))
        .collect()
}

fn incoming_call(state: &WireState, call: &CallWire) -> IncomingCallWire {
    IncomingCallWire {
        call_id: call.id.clone(),
        name: call.display_name.clone(),
        number: call.peer.clone(),
        account_label: state
            .accounts
            .iter()
            .find(|account| account.id == call.account_id)
            .map(|account| account.label.clone())
            .unwrap_or_default(),
        waiting: state.calls.iter().any(|other| other.id != call.id),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Listed,
    Show,
    Hide,
}

#[derive(Debug, Default)]
pub struct Ringing {
    calls: Vec<IncomingCallWire>,
}

impl Ringing {
    pub fn update(&mut self, calls: Vec<IncomingCallWire>) -> Option<Change> {
        if calls == self.calls {
            return None;
        }
        let change = match (self.calls.is_empty(), calls.is_empty()) {
            (true, false) => Change::Show,
            (false, true) => Change::Hide,
            _ => Change::Listed,
        };
        self.calls = calls;
        Some(change)
    }

    pub fn calls(&self) -> &[IncomingCallWire] {
        &self.calls
    }

    pub fn ids(&self) -> Vec<String> {
        self.calls.iter().map(|call| call.call_id.clone()).collect()
    }
}

pub trait Panel: Send + Sync + 'static {
    fn show(&self);
    fn hide(&self);
}

pub struct AppPanel<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> AppPanel<R> {
    pub fn new(app: AppHandle<R>) -> AppPanel<R> {
        AppPanel { app }
    }
}

impl<R: Runtime> Panel for AppPanel<R> {
    fn show(&self) {
        if let Err(error) = windows::show_incoming(&self.app) {
            report("show incoming window", &error);
        }
    }

    fn hide(&self) {
        if let Err(error) = windows::hide_incoming(&self.app) {
            report("hide incoming window", &error);
        }
    }
}

pub async fn drive_panel(mut wanted: watch::Receiver<bool>, panel: Arc<dyn Panel>) {
    while wanted.changed().await.is_ok() {
        let show = *wanted.borrow_and_update();
        let panel = Arc::clone(&panel);
        let applied = tokio::task::spawn_blocking(move || {
            if show {
                panel.show();
            } else {
                panel.hide();
            }
        })
        .await;
        if let Err(error) = applied {
            report("incoming window", &error);
        }
    }
}

#[cfg(test)]
mod tests;
