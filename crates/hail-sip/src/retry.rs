use std::time::{Duration, Instant};

use crate::event::RegistrationFailure;

pub(crate) const RETRY_CEILING: Duration = Duration::from_secs(60);
pub(crate) const CHECK_DELAY: Duration = Duration::from_secs(35);
const RETRY_FIRST_SECS: u64 = 2;

#[cfg(not(test))]
pub(crate) fn check_delay() -> Duration {
    CHECK_DELAY
}

#[cfg(test)]
pub(crate) fn check_delay() -> Duration {
    check_override::get()
}

#[cfg(test)]
pub(crate) mod check_override {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static MILLIS: AtomicU64 = AtomicU64::new(super::CHECK_DELAY.as_secs() * 1_000);

    pub(crate) fn set(delay: Duration) {
        MILLIS.store(
            u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
            Ordering::SeqCst,
        );
    }

    pub(crate) fn get() -> Duration {
        Duration::from_millis(MILLIS.load(Ordering::SeqCst))
    }
}

pub(crate) fn retry_delay(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(u64::BITS - 2);
    let secs = RETRY_FIRST_SECS.saturating_mul(1u64 << doublings);
    Duration::from_secs(secs).min(RETRY_CEILING)
}

pub(crate) fn retries(failure: &RegistrationFailure) -> bool {
    matches!(
        failure,
        RegistrationFailure::Network | RegistrationFailure::Timeout
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Retry {
    failures: u32,
    due: Option<Instant>,
    check: Option<Instant>,
}

impl Retry {
    pub(crate) fn failed(&mut self, now: Instant) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let delay = retry_delay(self.failures);
        self.due = Some(now + delay);
        delay
    }

    pub(crate) fn cancel(&mut self) {
        self.due = None;
    }

    pub(crate) fn restart(&mut self) {
        self.failures = 0;
        self.due = None;
    }

    pub(crate) fn take_due(&mut self, now: Instant) -> bool {
        match self.due {
            Some(due) if due <= now => {
                self.due = None;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn check_after(&mut self, now: Instant, delay: Duration) {
        self.check = Some(now + delay);
    }

    pub(crate) fn cancel_check(&mut self) {
        self.check = None;
    }

    pub(crate) fn take_check(&mut self, now: Instant) -> bool {
        match self.check {
            Some(check) if check <= now => {
                self.check = None;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        self.due
    }
}
