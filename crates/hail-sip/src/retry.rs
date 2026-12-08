use std::time::{Duration, Instant};

use crate::event::RegistrationFailure;

pub(crate) const RETRY_CEILING: Duration = Duration::from_secs(60);
const RETRY_FIRST_SECS: u64 = 2;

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

    pub(crate) fn due(&self) -> Option<Instant> {
        self.due
    }
}
