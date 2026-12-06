use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::audio::AudioRole;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CoreEvent {
    Started,
    SettingsChanged { key: String },
    EventsSkipped { count: u64 },
    ProvisioningChanged,
    AccountsChanged,
    HistoryChanged,
    AudioDevicesChanged,
    AudioDevicesUnavailable,
    AudioRouteChanged { role: AudioRole },
    AudioRouteFailed { role: AudioRole },
}

#[derive(Clone)]
pub(crate) struct EventBus {
    sender: Arc<Mutex<Option<broadcast::Sender<CoreEvent>>>>,
}

impl EventBus {
    pub(crate) fn new(capacity: usize) -> EventBus {
        let (sender, _) = broadcast::channel(capacity);
        EventBus {
            sender: Arc::new(Mutex::new(Some(sender))),
        }
    }

    pub(crate) fn publish(&self, event: CoreEvent) {
        let guard = self.sender.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sender) = guard.as_ref() {
            let _ = sender.send(event);
        }
    }

    pub(crate) fn subscribe(&self) -> Option<EventSubscription> {
        let guard = self.sender.lock().unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().map(|sender| EventSubscription {
            receiver: sender.subscribe(),
            started_pending: true,
        })
    }

    pub(crate) fn close(&self) {
        self.sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }
}

pub struct EventSubscription {
    receiver: broadcast::Receiver<CoreEvent>,
    started_pending: bool,
}

impl EventSubscription {
    pub async fn recv(&mut self) -> Option<CoreEvent> {
        if self.started_pending {
            self.started_pending = false;
            return Some(CoreEvent::Started);
        }
        match self.receiver.recv().await {
            Ok(event) => Some(event),
            Err(RecvError::Lagged(count)) => Some(CoreEvent::EventsSkipped { count }),
            Err(RecvError::Closed) => None,
        }
    }
}
