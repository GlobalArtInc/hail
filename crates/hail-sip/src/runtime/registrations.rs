use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::c_int;
use std::ptr::NonNull;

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
    released: RefCell<BTreeSet<AccountId>>,
}

impl EngineCtx {
    pub(super) fn pause_registrations(&self, paused: bool) -> Result<(), EngineError> {
        if !paused {
            self.registrations.paused.set(false);
            return self.network_changed();
        }
        if self.registrations.paused.replace(true) {
            return Ok(());
        }
        let user_agents: Vec<(AccountId, NonNull<ffi::Ua>)> = self
            .state
            .borrow_mut()
            .accounts
            .iter_mut()
            .map(|(account, entry)| {
                entry.retry.cancel();
                (*account, entry.ua)
            })
            .collect();
        {
            let mut released = self.registrations.released.borrow_mut();
            released.clear();
            released.extend(user_agents.iter().map(|(account, _)| *account));
        }
        for (_, ua) in user_agents {
            if list_contains(unsafe { ffi::uag_list() }, ua.as_ptr().cast()) {
                unsafe { ua_unregister(ua.as_ptr()) };
            }
        }
        Ok(())
    }

    pub(super) fn start_registration(&self, account: AccountId, ua: NonNull<ffi::Ua>) -> c_int {
        if self.registrations.paused.get() {
            self.registrations.released.borrow_mut().insert(account);
            return 0;
        }
        self.registrations.released.borrow_mut().remove(&account);
        unsafe { ffi::ua_register(ua.as_ptr()) }
    }

    pub(super) fn released(&self, account: AccountId) -> bool {
        self.registrations.released.borrow().contains(&account)
    }
}
