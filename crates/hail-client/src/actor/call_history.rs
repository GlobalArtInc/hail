use std::sync::{Arc, Weak};

use hail_core::call_model::CallRecord;
use hail_core::history::{CallTiming, History, HistoryAccount, NewEntry};
use hail_core::provisioning::ProvisioningStatus;
use hail_proto::discovery::Issuer;

use super::calls::Owner;
use super::{Actor, SessionState, Work};

pub(super) fn still_running(ending: bool, status: &ProvisioningStatus) -> bool {
    !ending
        && !matches!(
            status,
            ProvisioningStatus::Revoked { .. } | ProvisioningStatus::SignedOut { .. }
        )
}

pub(super) async fn purge_after_wipe(history: &History, issuer: &Issuer) {
    match history.purge_issuer(issuer.as_str()).await {
        Ok(0) => {}
        Ok(removed) => {
            tracing::info!(
                removed,
                "history recorded during the wipe of a session removed"
            );
        }
        Err(error) => {
            tracing::warn!(%error, "the history of a wiped session could not be purged");
        }
    }
}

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
                            && still_running(
                                provisioning.is_ending(),
                                &provisioning.snapshot().status,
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
        self.calls.note_failure(record, &meta.account_id);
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
