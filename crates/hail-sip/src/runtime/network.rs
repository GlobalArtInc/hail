use std::time::Instant;

use hail_sip_sys::ffi;

use super::{EngineCtx, list_contains};
use crate::engine::{AccountId, StopKind};
use crate::error::EngineError;
use crate::reason;
use crate::retry::{self, check_delay};

impl EngineCtx {
    pub(super) fn network_changed(&self) -> Result<(), EngineError> {
        self.network_pending.set(true);
        let mut reset = self.network_retry.get();
        reset.restart();
        self.network_retry.set(reset);
        self.apply_network_change(Instant::now());
        Ok(())
    }

    pub(super) fn apply_network_change(&self, now: Instant) {
        if !self.network_pending.get() || !self.running() || self.has_calls() {
            return;
        }
        let mut reset = self.network_retry.get();
        if reset.due().is_some_and(|due| due > now) {
            return;
        }
        let code = unsafe { ffi::hail_sip_network_reset() };
        let verified = self.refresh_verifier();
        if code != 0 || verified.is_err() {
            reset.failed(now);
            self.network_retry.set(reset);
            return;
        }
        reset.restart();
        self.network_retry.set(reset);
        self.network_pending.set(false);
        let accounts: Vec<AccountId> = {
            let mut state = self.state.borrow_mut();
            for entry in state.accounts.values_mut() {
                entry.retry.restart();
                entry.retry.check_after(now, check_delay());
            }
            state.accounts.keys().copied().collect()
        };
        for account in accounts {
            self.register_again(account, now);
        }
    }

    pub(super) fn retry_registrations(&self, now: Instant) {
        if !self.running() {
            return;
        }
        let due: Vec<AccountId> = self
            .state
            .borrow_mut()
            .accounts
            .iter_mut()
            .filter_map(|(account, entry)| {
                let due = entry.retry.take_due(now);
                let check = entry.retry.take_check(now);
                (due || check).then_some(*account)
            })
            .collect();
        for account in due {
            self.register_again(account, now);
        }
    }

    pub(super) fn register_again(&self, account: AccountId, now: Instant) {
        let Some(ua) = self
            .state
            .borrow()
            .accounts
            .get(&account)
            .map(|entry| entry.ua)
        else {
            return;
        };
        if !list_contains(unsafe { ffi::uag_list() }, ua.as_ptr().cast()) {
            return;
        }
        let code = self.start_registration(account, ua);
        if code == 0 {
            return;
        }
        if let Some(entry) = self.state.borrow_mut().accounts.get_mut(&account)
            && entry.retry.due().is_none()
            && retry::retries(&reason::registration_error(code, entry.tls))
        {
            entry.retry.failed(now);
        }
    }

    fn running(&self) -> bool {
        self.stopping.get() == StopKind::None && !self.fault.get()
    }

    fn has_calls(&self) -> bool {
        !self.state.borrow().calls.is_empty()
    }
}
