use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use uuid::Uuid;

pub(super) const WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Admission {
    Allow,
    Limit { retry_after_secs: u64 },
}

#[derive(Debug, Clone, Copy)]
struct Window {
    started: Instant,
    count: u32,
}

fn seconds_left(started: Instant, now: Instant) -> u64 {
    let remaining = WINDOW.saturating_sub(now.saturating_duration_since(started));
    let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    seconds.max(1)
}

#[derive(Debug)]
struct Windows {
    capacity: usize,
    entries: HashMap<Uuid, Window>,
    starts: BTreeSet<(Instant, Uuid)>,
}

impl Windows {
    fn expire(&mut self, now: Instant) {
        while let Some(&(started, user)) = self.starts.first() {
            if now.saturating_duration_since(started) < WINDOW {
                return;
            }
            self.starts.pop_first();
            self.entries.remove(&user);
        }
    }
}

#[derive(Debug)]
pub(super) struct Limiter {
    per_user: u32,
    windows: Mutex<Windows>,
}

impl Limiter {
    pub(super) fn new(per_user: u32, capacity: usize) -> Limiter {
        Limiter {
            per_user: per_user.max(1),
            windows: Mutex::new(Windows {
                capacity: capacity.max(1),
                entries: HashMap::new(),
                starts: BTreeSet::new(),
            }),
        }
    }

    pub(super) fn admit(&self, user_id: Uuid, now: Instant) -> Admission {
        let mut guard = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let windows = &mut *guard;
        windows.expire(now);
        let full = windows.entries.len() >= windows.capacity;
        let window = match windows.entries.entry(user_id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(_) if full => {
                return Admission::Limit {
                    retry_after_secs: windows
                        .starts
                        .first()
                        .map_or(1, |&(started, _)| seconds_left(started, now)),
                };
            }
            Entry::Vacant(entry) => {
                windows.starts.insert((now, user_id));
                entry.insert(Window {
                    started: now,
                    count: 0,
                })
            }
        };
        if window.count >= self.per_user {
            return Admission::Limit {
                retry_after_secs: seconds_left(window.started, now),
            };
        }
        window.count += 1;
        Admission::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn consistent(limiter: &Limiter) -> usize {
        let windows = limiter.windows.lock().unwrap();
        assert_eq!(windows.entries.len(), windows.starts.len());
        for (started, user) in &windows.starts {
            assert_eq!(windows.entries[user].started, *started);
        }
        windows.entries.len()
    }

    #[test]
    fn a_user_gets_the_limit_per_window_and_the_seconds_until_it_ends() {
        let limiter = Limiter::new(2, 100);
        let start = Instant::now();
        let (ada, bob) = (Uuid::now_v7(), Uuid::now_v7());
        assert_eq!(limiter.admit(ada, start), Admission::Allow);
        assert_eq!(limiter.admit(ada, start), Admission::Allow);
        let later = start + Duration::from_millis(20_500);
        assert_eq!(
            limiter.admit(ada, later),
            Admission::Limit {
                retry_after_secs: 40
            }
        );
        assert_eq!(limiter.admit(bob, later), Admission::Allow);
        assert_eq!(limiter.admit(ada, start + WINDOW), Admission::Allow);
        assert_eq!(consistent(&limiter), 2);
    }

    #[test]
    fn a_full_table_refuses_new_users_until_the_oldest_window_ends() {
        let limiter = Limiter::new(5, 2);
        let start = Instant::now();
        let (ada, bob) = (Uuid::now_v7(), Uuid::now_v7());
        assert_eq!(limiter.admit(ada, start), Admission::Allow);
        assert_eq!(
            limiter.admit(bob, start + Duration::from_secs(10)),
            Admission::Allow
        );
        let crowded = start + Duration::from_millis(30_500);
        assert_eq!(
            limiter.admit(Uuid::now_v7(), crowded),
            Admission::Limit {
                retry_after_secs: 30
            }
        );
        assert_eq!(limiter.admit(ada, crowded), Admission::Allow);
        assert_eq!(limiter.admit(bob, crowded), Admission::Allow);
        assert_eq!(consistent(&limiter), 2);
        assert_eq!(
            limiter.admit(Uuid::now_v7(), start + WINDOW),
            Admission::Allow
        );
        assert_eq!(consistent(&limiter), 2);
    }

    #[test]
    fn a_crowded_table_never_resets_the_count_of_a_tracked_user() {
        let limiter = Limiter::new(1, 1);
        let start = Instant::now();
        let ada = Uuid::now_v7();
        assert_eq!(limiter.admit(ada, start), Admission::Allow);
        for offset in 1..5 {
            let at = start + Duration::from_secs(offset);
            assert!(matches!(
                limiter.admit(Uuid::now_v7(), at),
                Admission::Limit { .. }
            ));
            assert!(matches!(limiter.admit(ada, at), Admission::Limit { .. }));
        }
        assert_eq!(consistent(&limiter), 1);
    }
}
