use std::sync::Arc;

use hail_core::accounts::AccountOrigin;
use hail_core::call_model::AccountRef;

use super::calls::{CallMeta, Owner};
use super::convert::MANUAL_KEY_PREFIX;
use super::{Actor, SessionState};
use crate::engine::{EngineAccount, LineRegistration};
use crate::error::ErrorCode;

impl Actor {
    pub(super) fn account_line(
        &self,
        account_id: &str,
    ) -> Result<(EngineAccount, String), ErrorCode> {
        let snapshot = self.manual.snapshot();
        let entry = snapshot
            .accounts
            .iter()
            .find(|entry| entry.id.as_deref() == Some(account_id))
            .ok_or(ErrorCode::NotFound)?;
        let key = match entry.origin {
            AccountOrigin::Provisioned => account_id.to_owned(),
            AccountOrigin::Manual => format!("{MANUAL_KEY_PREFIX}{account_id}"),
        };
        let lines = self.lines.view();
        let info = lines.get(&key).ok_or(ErrorCode::Unavailable)?;
        match info.registration {
            Some(LineRegistration::Registered | LineRegistration::Registering) => {
                Ok((info.account, info.aor.clone()))
            }
            _ => Err(ErrorCode::Unavailable),
        }
    }

    pub(super) fn engine_aor(&self, account: AccountRef) -> Option<String> {
        let engine = EngineAccount(account.get());
        self.lines
            .view()
            .into_values()
            .find(|info| info.account == engine)
            .map(|info| info.aor)
    }

    fn owner_of(&self, account: AccountRef) -> (String, Owner) {
        let engine = EngineAccount(account.get());
        let lines = self.lines.view();
        let Some(key) = lines
            .iter()
            .find(|(_, info)| info.account == engine)
            .map(|(key, _)| key.clone())
        else {
            return (String::new(), Owner::Unknown);
        };
        if let Some(id) = key.strip_prefix(MANUAL_KEY_PREFIX) {
            return (id.to_owned(), Owner::Manual(id.to_owned()));
        }
        let owner = match (&self.session, &self.provisioning) {
            (SessionState::SignedIn { issuer, .. }, Some(provisioning)) => Owner::Provisioned {
                issuer: issuer.clone(),
                session: Arc::downgrade(provisioning),
                account: key.clone(),
            },
            _ => Owner::Unknown,
        };
        (key, owner)
    }

    pub(super) fn sync_calls(&mut self) {
        let now = self.clock.wall();
        let calls: Vec<_> = self
            .calls
            .model
            .calls()
            .map(|call| (call.id(), call.account(), call.is_established()))
            .collect();
        for (id, account, established) in calls {
            if !self.calls.meta.contains_key(&id) {
                let (account_id, owner) = self.owner_of(account);
                let touched = self.calls.stamp;
                self.calls.meta.insert(
                    id,
                    CallMeta {
                        account_id,
                        owner,
                        started: now,
                        answered: None,
                        muted: false,
                        mute_seq: 0,
                        mutes_in_flight: 0,
                        touched,
                    },
                );
            }
            if established
                && let Some(meta) = self.calls.meta.get_mut(&id)
                && meta.answered.is_none()
            {
                meta.answered = Some(now);
            }
        }
        let model = &self.calls.model;
        self.calls.meta.retain(|id, _| model.call(*id).is_some());
    }
}
