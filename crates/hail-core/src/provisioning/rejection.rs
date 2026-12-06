use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub(crate) struct Rejections {
    refreshed: AtomicBool,
}

impl Rejections {
    pub(crate) fn may_refresh(&self) -> bool {
        !self.refreshed.load(Ordering::SeqCst)
    }

    pub(crate) fn refreshed(&self) {
        self.refreshed.store(true, Ordering::SeqCst);
    }

    pub(crate) fn accepted(&self) {
        self.refreshed.store(false, Ordering::SeqCst);
    }
}
