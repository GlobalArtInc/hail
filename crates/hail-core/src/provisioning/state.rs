use std::sync::{Mutex, PoisonError};

use hail_proto::profile::ProfileUser;
use hail_proto::tolerant::UpdateReason;
use tokio::sync::{Notify, watch};

use crate::accounts::ManualAccess;
use crate::events::{CoreEvent, EventBus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvisioningStatus {
    Starting,
    Online,
    Offline,
    GraceExpired,
    UpdateRequired,
    Revoked { complete: bool },
    SignedOut { complete: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineState {
    Pending,
    Active,
    NeedsUpdate(UpdateReason),
    NoCredentials,
    Refused { status: u16 },
    Failed(String),
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionedAccount {
    pub id: Option<String>,
    pub label: Option<String>,
    pub state: LineState,
    pub edge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisioningSnapshot {
    pub status: ProvisioningStatus,
    pub accounts: Vec<ProvisionedAccount>,
    pub events_connected: bool,
    pub problems: Vec<String>,
    pub user: Option<ProfileUser>,
    pub push_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    SessionEnded,
    SessionRevoked,
    DeviceRevoked,
    SignedOut,
}

pub(crate) struct Shared {
    pub(crate) changed: Notify,
    pub(crate) connected: watch::Sender<bool>,
    pub(crate) revoked: watch::Sender<Option<Cause>>,
    pub(crate) access: watch::Sender<ManualAccess>,
    pub(crate) network: watch::Sender<u64>,
    snapshot: Mutex<ProvisioningSnapshot>,
    bus: EventBus,
}

impl Shared {
    pub(crate) fn new(bus: EventBus) -> Shared {
        Shared {
            changed: Notify::new(),
            connected: watch::Sender::new(false),
            revoked: watch::Sender::new(None),
            access: watch::Sender::new(ManualAccess::Pending),
            network: watch::Sender::new(0),
            snapshot: Mutex::new(ProvisioningSnapshot {
                status: ProvisioningStatus::Starting,
                accounts: Vec::new(),
                events_connected: false,
                problems: Vec::new(),
                user: None,
                push_enabled: false,
            }),
            bus,
        }
    }

    pub(crate) fn network_changed(&self) {
        self.network
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    pub(crate) fn history_purged(&self) {
        self.bus.publish(CoreEvent::HistoryChanged);
    }

    pub(crate) fn revoke(&self, cause: Cause) {
        self.revoked.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(cause);
            true
        });
    }

    pub(crate) fn set_access(&self, access: ManualAccess) {
        self.access.send_if_modified(|current| {
            if *current == access {
                return false;
            }
            *current = access;
            true
        });
    }

    pub(crate) fn revocation(&self) -> Option<Cause> {
        *self.revoked.borrow()
    }

    pub(crate) fn set_connected(&self, connected: bool) {
        let changed = self.connected.send_if_modified(|current| {
            let changed = *current != connected;
            *current = connected;
            changed
        });
        if changed {
            self.update(|snapshot| snapshot.events_connected = connected);
        }
    }

    pub(crate) fn snapshot(&self) -> ProvisioningSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut ProvisioningSnapshot)) {
        let changed = {
            let mut snapshot = self.snapshot.lock().unwrap_or_else(PoisonError::into_inner);
            let before = snapshot.clone();
            change(&mut snapshot);
            *snapshot != before
        };
        if changed {
            self.bus.publish(CoreEvent::ProvisioningChanged);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_access_starts_pending_until_the_actor_announces_a_profile() {
        let shared = Shared::new(EventBus::new(4));
        assert_eq!(*shared.access.borrow(), ManualAccess::Pending);
        assert!(!shared.access.borrow().permits("pbx.example"));
    }
}
