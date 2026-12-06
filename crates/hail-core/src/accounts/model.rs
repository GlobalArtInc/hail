use std::sync::{Arc, Mutex, PoisonError};

use hail_proto::profile::{Srtp, Transport};

use crate::accounts::access::ManualAccess;
use crate::events::{CoreEvent, EventBus};
use crate::provisioning::{LineState, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountOrigin {
    Provisioned,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountStatus {
    Line(LineState),
    DisabledByPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualDetails {
    pub display_name: Option<String>,
    pub username: String,
    pub auth_user: Option<String>,
    pub domain: String,
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: Srtp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountEntry {
    pub origin: AccountOrigin,
    pub id: Option<String>,
    pub label: Option<String>,
    pub locked: bool,
    pub status: AccountStatus,
    pub manual: Option<ManualDetails>,
}

impl AccountEntry {
    pub fn visible(&self) -> bool {
        self.status != AccountStatus::DisabledByPolicy
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsSnapshot {
    pub access: ManualAccess,
    pub accounts: Vec<AccountEntry>,
    pub problems: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ManualState {
    pub(crate) access: ManualAccess,
    pub(crate) entries: Vec<AccountEntry>,
    pub(crate) problems: Vec<String>,
}

struct Inner {
    manual: ManualState,
    provisioning: Option<Arc<Shared>>,
}

pub(crate) struct View {
    inner: Mutex<Inner>,
    bus: EventBus,
}

impl View {
    pub(crate) fn new(bus: EventBus, manual: ManualState) -> View {
        View {
            inner: Mutex::new(Inner {
                manual,
                provisioning: None,
            }),
            bus,
        }
    }

    pub(crate) fn set(&self, manual: ManualState) {
        let changed = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = inner.manual != manual;
            inner.manual = manual;
            changed
        };
        if changed {
            self.bus.publish(CoreEvent::AccountsChanged);
        }
    }

    pub(crate) fn follow(&self, source: Option<Arc<Shared>>) {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .provisioning = source;
        self.bus.publish(CoreEvent::AccountsChanged);
    }

    pub(crate) fn snapshot(&self) -> AccountsSnapshot {
        let (manual, provisioning) = {
            let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            (inner.manual.clone(), inner.provisioning.clone())
        };
        let mut accounts: Vec<AccountEntry> = provisioning
            .map(|shared| shared.snapshot().accounts)
            .unwrap_or_default()
            .into_iter()
            .map(|account| AccountEntry {
                origin: AccountOrigin::Provisioned,
                id: account.id,
                label: account.label,
                locked: true,
                status: AccountStatus::Line(account.state),
                manual: None,
            })
            .collect();
        accounts.extend(manual.entries);
        AccountsSnapshot {
            access: manual.access,
            accounts,
            problems: manual.problems,
        }
    }
}
