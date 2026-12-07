use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use uuid::Uuid;

pub const WINDOW: Duration = Duration::from_secs(60);
pub const AT_ONCE_PER_ORGANISATION: usize = 2;
const MAX_TRACKED_ADMINISTRATORS: usize = 10_000;

#[derive(Default)]
struct Usage {
    windows: HashMap<(Uuid, Uuid), VecDeque<Instant>>,
    running: HashMap<Uuid, usize>,
}

pub struct CheckLimiter {
    per_minute: usize,
    at_once: usize,
    usage: Arc<Mutex<Usage>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryAfter(pub u64);

pub struct Slot {
    usage: Arc<Mutex<Usage>>,
    org: Uuid,
}

fn locked(usage: &Mutex<Usage>) -> MutexGuard<'_, Usage> {
    usage.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut usage = locked(&self.usage);
        if let Some(running) = usage.running.get_mut(&self.org) {
            *running = running.saturating_sub(1);
            if *running == 0 {
                usage.running.remove(&self.org);
            }
        }
    }
}

fn seconds_up(duration: Duration) -> u64 {
    let whole = duration.as_secs();
    if duration.subsec_nanos() > 0 {
        whole + 1
    } else {
        whole.max(1)
    }
}

fn live(window: &VecDeque<Instant>, now: Instant) -> bool {
    window
        .back()
        .is_some_and(|last| now.saturating_duration_since(*last) < WINDOW)
}

impl CheckLimiter {
    pub fn new(per_minute: u32, at_once: usize) -> CheckLimiter {
        CheckLimiter {
            per_minute: usize::try_from(per_minute).unwrap_or(usize::MAX).max(1),
            at_once: at_once.max(1),
            usage: Arc::new(Mutex::new(Usage::default())),
        }
    }

    pub fn admit(
        &self,
        org: Uuid,
        administrator: Uuid,
        now: Instant,
        busy_retry: Duration,
    ) -> Result<Slot, RetryAfter> {
        let mut usage = locked(&self.usage);
        let key = (org, administrator);
        if let Some(window) = usage.windows.get_mut(&key) {
            while window
                .front()
                .is_some_and(|at| now.saturating_duration_since(*at) >= WINDOW)
            {
                window.pop_front();
            }
            if window.len() >= self.per_minute
                && let Some(oldest) = window.front()
            {
                let left = (*oldest + WINDOW).saturating_duration_since(now);
                return Err(RetryAfter(seconds_up(left)));
            }
        }
        if usage.running.get(&org).copied().unwrap_or(0) >= self.at_once {
            return Err(RetryAfter(seconds_up(busy_retry)));
        }
        if !usage.windows.contains_key(&key) && usage.windows.len() >= MAX_TRACKED_ADMINISTRATORS {
            usage.windows.retain(|_, window| live(window, now));
            if usage.windows.len() >= MAX_TRACKED_ADMINISTRATORS {
                return Err(RetryAfter(seconds_up(WINDOW)));
            }
        }
        usage.windows.entry(key).or_default().push_back(now);
        *usage.running.entry(org).or_default() += 1;
        Ok(Slot {
            usage: Arc::clone(&self.usage),
            org,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUSY: Duration = Duration::from_secs(15);

    #[test]
    fn each_administrator_gets_a_sliding_minute_of_checks() {
        let limiter = CheckLimiter::new(6, 100);
        let (org, ada, bob) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let start = Instant::now();
        for second in [0, 0, 0, 30, 30, 30] {
            drop(
                limiter
                    .admit(org, ada, start + Duration::from_secs(second), BUSY)
                    .unwrap(),
            );
        }
        let refused = limiter.admit(org, ada, start + Duration::from_secs(45), BUSY);
        assert_eq!(refused.err(), Some(RetryAfter(15)));
        assert!(
            limiter
                .admit(org, bob, start + Duration::from_secs(45), BUSY)
                .is_ok()
        );
        for _ in 0..3 {
            drop(
                limiter
                    .admit(org, ada, start + Duration::from_secs(61), BUSY)
                    .unwrap(),
            );
        }
        assert_eq!(
            limiter
                .admit(org, ada, start + Duration::from_secs(62), BUSY)
                .err(),
            Some(RetryAfter(28))
        );
        assert!(
            limiter
                .admit(org, ada, start + Duration::from_secs(91), BUSY)
                .is_ok()
        );
    }

    #[test]
    fn an_organisation_runs_two_checks_at_once() {
        let limiter = CheckLimiter::new(60, AT_ONCE_PER_ORGANISATION);
        let (org, other) = (Uuid::now_v7(), Uuid::now_v7());
        let now = Instant::now();
        let first = limiter.admit(org, Uuid::now_v7(), now, BUSY).unwrap();
        let second = limiter.admit(org, Uuid::now_v7(), now, BUSY).unwrap();
        assert_eq!(
            limiter.admit(org, Uuid::now_v7(), now, BUSY).err(),
            Some(RetryAfter(15))
        );
        assert!(limiter.admit(other, Uuid::now_v7(), now, BUSY).is_ok());
        drop(first);
        let third = limiter.admit(org, Uuid::now_v7(), now, BUSY).unwrap();
        drop((second, third));
        assert!(locked(&limiter.usage).running.is_empty());
    }
}
