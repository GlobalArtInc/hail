use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::c_int;
use std::ptr::NonNull;
use std::time::Instant;

use hail_sip_sys::ffi;

use super::{EngineCtx, list_contains};
use crate::engine::AccountId;
use crate::error::EngineError;

unsafe extern "C" {
    fn ua_unregister(ua: *mut ffi::Ua);
}

#[derive(Default)]
pub(super) struct Registrations {
    paused: Cell<bool>,
    off: RefCell<BTreeSet<AccountId>>,
    released: RefCell<BTreeSet<AccountId>>,
}

impl EngineCtx {
    pub(super) fn pause_registrations(&self, paused: bool) -> Result<(), EngineError> {
        self.registrations.paused.set(paused);
        if !paused {
            self.registrations.off.borrow_mut().clear();
            return self.network_changed();
        }
        let accounts: Vec<AccountId> = self.state.borrow().accounts.keys().copied().collect();
        self.release_registrations(&accounts);
        Ok(())
    }

    pub(super) fn set_registration(&self, account: AccountId, on: bool) -> Result<(), EngineError> {
        if !self.state.borrow().accounts.contains_key(&account) {
            return Err(EngineError::UnknownAccount);
        }
        if !on {
            self.release_registrations(&[account]);
            if let Some(entry) = self.state.borrow_mut().accounts.get_mut(&account) {
                entry.retry.cancel_check();
            }
            return Ok(());
        }
        if !self.registrations.off.borrow_mut().remove(&account) {
            return Ok(());
        }
        if let Some(entry) = self.state.borrow_mut().accounts.get_mut(&account) {
            entry.retry.restart();
            entry.retry.cancel_check();
        }
        self.register_again(account, Instant::now());
        Ok(())
    }

    fn release_registrations(&self, accounts: &[AccountId]) {
        let user_agents: Vec<NonNull<ffi::Ua>> = {
            let mut state = self.state.borrow_mut();
            let mut off = self.registrations.off.borrow_mut();
            let mut released = self.registrations.released.borrow_mut();
            accounts
                .iter()
                .filter_map(|account| {
                    let entry = state.accounts.get_mut(account)?;
                    if !off.insert(*account) {
                        return None;
                    }
                    released.insert(*account);
                    entry.retry.cancel();
                    Some(entry.ua)
                })
                .collect()
        };
        for ua in user_agents {
            if list_contains(unsafe { ffi::uag_list() }, ua.as_ptr().cast()) {
                unsafe { ua_unregister(ua.as_ptr()) };
            }
        }
    }

    pub(super) fn begin_registration(&self, account: AccountId, ua: NonNull<ffi::Ua>) -> c_int {
        if self.registrations.paused.get() {
            self.registrations.off.borrow_mut().insert(account);
        }
        self.start_registration(account, ua)
    }

    pub(super) fn start_registration(&self, account: AccountId, ua: NonNull<ffi::Ua>) -> c_int {
        if self.registrations.off.borrow().contains(&account) {
            self.registrations.released.borrow_mut().insert(account);
            return 0;
        }
        self.registrations.released.borrow_mut().remove(&account);
        unsafe { ffi::ua_register(ua.as_ptr()) }
    }

    pub(super) fn released(&self, account: AccountId) -> bool {
        self.registrations.released.borrow().contains(&account)
    }

    pub(super) fn forget_registration(&self, account: AccountId) {
        self.registrations.off.borrow_mut().remove(&account);
        self.registrations.released.borrow_mut().remove(&account);
    }
}
