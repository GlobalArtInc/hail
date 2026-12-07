use std::sync::{Arc, Weak};

use hail_core::call_model::CallRecord;
use hail_core::history::{CallTiming, HistoryAccount, NewEntry};
use hail_core::provisioning::ProvisioningStatus;

use super::calls::Owner;
use super::{Actor, SessionState, Work};

impl Actor {
    fn history_account(&mut self, owner: &Owner) -> Option<HistoryAccount> {
        match owner {
            Owner::Manual(id) => Some(HistoryAccount::manual(id)),
            Owner::Unknown => None,
            Owner::Provisioned {
                issuer,
                session,
                account,
            } => {
                self.observe();
                let live = match (&self.session, &self.provisioning) {
                    (
                        SessionState::SignedIn {
                            issuer: current, ..
                        },
                        Some(provisioning),
                    ) => {
                        current == issuer
                            && Weak::ptr_eq(session, &Arc::downgrade(provisioning))
                            && !matches!(
                                provisioning.snapshot().status,
                                ProvisioningStatus::Revoked { .. }
                                    | ProvisioningStatus::SignedOut { .. }
                            )
                    }
                    _ => false,
                };
                live.then(|| HistoryAccount::provisioned(issuer.as_str(), account))
            }
        }
    }

    pub(super) fn record_call(&mut self, record: &CallRecord) {
        let Some(meta) = self.calls.meta.remove(&record.call) else {
            return;
        };
        let Some(account) = self.history_account(&meta.owner) else {
            tracing::info!("the call of an ended session is not recorded in the history");
            return;
        };
        let timing = CallTiming {
            started: meta.started,
            connected: meta.answered,
            ended: self.clock.wall(),
        };
        let entry = NewEntry::from_call(record, account, timing);
        let history = self.core.history();
        self.queue(None, async move {
            if let Err(error) = history.record(entry).await {
                tracing::warn!(%error, "a call could not be recorded in the history");
            }
            Work::Ended
        });
    }
}
