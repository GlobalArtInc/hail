use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::config::CredentialsConfig;

pub(super) const WINDOW: Duration = Duration::from_secs(60);
pub(super) const CAPACITY: usize = 10_000;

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
    examined: u64,
}

impl Windows {
    fn new(capacity: usize) -> Windows {
        Windows {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            starts: BTreeSet::new(),
            examined: 0,
        }
    }

    fn expire(&mut self, now: Instant) {
        while let Some(&(started, key)) = self.starts.first() {
            self.examined += 1;
            if now.saturating_duration_since(started) < WINDOW {
                return;
            }
            self.starts.pop_first();
            self.entries.remove(&key);
        }
    }

    fn active(&mut self, key: Uuid, now: Instant) -> Option<&Window> {
        self.expire(now);
        self.entries.get(&key)
    }

    fn current(&mut self, key: Uuid, now: Instant) -> Result<&mut Window, u64> {
        self.expire(now);
        let full = self.entries.len() >= self.capacity;
        match self.entries.entry(key) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(_) if full => Err(self
                .starts
                .first()
                .map_or(1, |&(started, _)| seconds_left(started, now))),
            Entry::Vacant(entry) => {
                self.starts.insert((now, key));
                Ok(entry.insert(Window {
                    started: now,
                    count: 0,
                }))
            }
        }
    }
}

#[derive(Debug)]
struct Counts {
    sessions: Windows,
    users: Windows,
    denials: Windows,
}

#[derive(Debug)]
pub(super) struct Limiter {
    per_session: u32,
    per_user: u32,
    audited_denials: u32,
    counts: Mutex<Counts>,
}

impl Limiter {
    pub(super) fn new(config: &CredentialsConfig, capacity: usize) -> Limiter {
        Limiter {
            per_session: config.per_minute.max(1),
            per_user: config.per_user_per_minute.max(1),
            audited_denials: config.audited_denials_per_minute.max(1),
            counts: Mutex::new(Counts {
                sessions: Windows::new(capacity),
                users: Windows::new(capacity),
                denials: Windows::new(capacity),
            }),
        }
    }

    pub(super) fn admit(&self, session_id: Uuid, user_id: Uuid, now: Instant) -> Admission {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let Counts {
            sessions, users, ..
        } = &mut *counts;
        let by_user = match users.current(user_id, now) {
            Ok(window) => window,
            Err(retry_after_secs) => return Admission::Limit { retry_after_secs },
        };
        if by_user.count >= self.per_user {
            let mut retry_after_secs = seconds_left(by_user.started, now);
            if let Some(by_session) = sessions.active(session_id, now)
                && by_session.count >= self.per_session
            {
                retry_after_secs = retry_after_secs.max(seconds_left(by_session.started, now));
            }
            return Admission::Limit { retry_after_secs };
        }
        let by_session = match sessions.current(session_id, now) {
            Ok(window) => window,
            Err(retry_after_secs) => return Admission::Limit { retry_after_secs },
        };
        if by_session.count >= self.per_session {
            return Admission::Limit {
                retry_after_secs: seconds_left(by_session.started, now),
            };
        }
        by_session.count += 1;
        by_user.count += 1;
        Admission::Allow
    }

    pub(super) fn audit_denial(&self, session_id: Uuid, now: Instant) -> bool {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        match counts.denials.current(session_id, now) {
            Ok(window) if window.count < self.audited_denials => {
                window.count += 1;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(per_minute: u32, per_user_per_minute: u32, audited: u32) -> CredentialsConfig {
        CredentialsConfig {
            per_minute,
            per_user_per_minute,
            audited_denials_per_minute: audited,
        }
    }

    fn consistent(windows: &Windows) {
        assert_eq!(windows.entries.len(), windows.starts.len());
        for (started, key) in &windows.starts {
            assert_eq!(windows.entries[key].started, *started);
        }
    }

    #[test]
    fn sessions_and_users_have_separate_windows_and_a_refusal_spends_neither() {
        let limiter = Limiter::new(&config(2, 3, 1), 100);
        let start = Instant::now();
        let (ada, first, second) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        assert_eq!(limiter.admit(first, ada, start), Admission::Allow);
        assert_eq!(limiter.admit(first, ada, start), Admission::Allow);
        let later = start + Duration::from_millis(20_500);
        assert_eq!(
            limiter.admit(first, ada, later),
            Admission::Limit {
                retry_after_secs: 40
            }
        );
        assert_eq!(limiter.admit(second, ada, later), Admission::Allow);
        assert!(matches!(
            limiter.admit(second, ada, later),
            Admission::Limit { .. }
        ));
        assert_eq!(
            limiter.admit(Uuid::now_v7(), Uuid::now_v7(), later),
            Admission::Allow
        );
        let next = start + WINDOW;
        assert_eq!(limiter.admit(first, ada, next), Admission::Allow);
        assert_eq!(limiter.admit(first, ada, next), Admission::Allow);
        assert_eq!(limiter.admit(second, ada, next), Admission::Allow);
        assert!(matches!(
            limiter.admit(second, ada, next),
            Admission::Limit { .. }
        ));
    }

    #[test]
    fn denial_audits_are_rationed_per_session() {
        let limiter = Limiter::new(&config(1, 1, 2), 100);
        let now = Instant::now();
        let session = Uuid::now_v7();
        assert!(limiter.audit_denial(session, now));
        assert!(limiter.audit_denial(session, now));
        assert!(!limiter.audit_denial(session, now));
        assert!(limiter.audit_denial(Uuid::now_v7(), now));
        assert!(limiter.audit_denial(session, now + WINDOW));
    }

    #[test]
    fn a_full_table_refuses_new_keys_until_a_window_ends() {
        let limiter = Limiter::new(&config(1, 100, 1), 3);
        let start = Instant::now();
        let user = Uuid::now_v7();
        for offset in 0..3 {
            let at = start + Duration::from_secs(offset);
            assert_eq!(limiter.admit(Uuid::now_v7(), user, at), Admission::Allow);
        }
        let at = start + Duration::from_millis(9_500);
        assert_eq!(
            limiter.admit(Uuid::now_v7(), user, at),
            Admission::Limit {
                retry_after_secs: 51
            }
        );
        assert_eq!(
            limiter.admit(Uuid::now_v7(), user, start + WINDOW),
            Admission::Allow
        );
        let counts = limiter.counts.lock().unwrap();
        assert_eq!(counts.sessions.entries.len(), 3);
        assert_eq!(counts.users.entries.len(), 1);
        consistent(&counts.sessions);
        consistent(&counts.users);
        drop(counts);
        let denials = Limiter::new(&config(1, 1, 5), 2);
        assert!(denials.audit_denial(Uuid::now_v7(), start));
        assert!(denials.audit_denial(Uuid::now_v7(), start));
        assert!(!denials.audit_denial(Uuid::now_v7(), start));
    }

    #[test]
    fn an_active_user_keeps_its_count_when_the_table_is_full() {
        let limiter = Limiter::new(&config(100, 2, 1), 3);
        let start = Instant::now();
        let (ada, session) = (Uuid::now_v7(), Uuid::now_v7());
        assert_eq!(limiter.admit(session, ada, start), Admission::Allow);
        assert_eq!(limiter.admit(session, ada, start), Admission::Allow);
        for offset in 1..=2 {
            let at = start + Duration::from_secs(offset);
            assert_eq!(
                limiter.admit(Uuid::now_v7(), Uuid::now_v7(), at),
                Admission::Allow
            );
        }
        let crowded = start + Duration::from_secs(3);
        for _ in 0..5 {
            assert!(matches!(
                limiter.admit(Uuid::now_v7(), Uuid::now_v7(), crowded),
                Admission::Limit { .. }
            ));
        }
        for _ in 0..3 {
            assert_eq!(
                limiter.admit(Uuid::now_v7(), ada, crowded),
                Admission::Limit {
                    retry_after_secs: 57
                }
            );
            assert!(matches!(
                limiter.admit(session, ada, crowded),
                Admission::Limit { .. }
            ));
        }
        assert_eq!(
            limiter.admit(session, ada, start + WINDOW),
            Admission::Allow
        );
    }

    #[test]
    fn admission_into_a_full_table_examines_a_bounded_number_of_windows() {
        let capacity = 2_000;
        let limiter = Limiter::new(&config(1, 1, 1), capacity);
        let start = Instant::now();
        for index in 0..capacity {
            let at = start + Duration::from_micros(index as u64);
            assert_eq!(
                limiter.admit(Uuid::now_v7(), Uuid::now_v7(), at),
                Admission::Allow
            );
        }
        let examined = |limiter: &Limiter| {
            let counts = limiter.counts.lock().unwrap();
            counts.sessions.examined + counts.users.examined
        };
        let before = examined(&limiter);
        let attempts = 1_000;
        let crowded = start + Duration::from_secs(1);
        for _ in 0..attempts {
            assert!(matches!(
                limiter.admit(Uuid::now_v7(), Uuid::now_v7(), crowded),
                Admission::Limit { .. }
            ));
        }
        assert!(examined(&limiter) - before <= 2 * attempts);
        let before = examined(&limiter);
        let later = start + WINDOW + Duration::from_secs(1);
        for _ in 0..attempts {
            assert_eq!(
                limiter.admit(Uuid::now_v7(), Uuid::now_v7(), later),
                Admission::Allow
            );
        }
        let expired = 2 * capacity as u64;
        assert!(examined(&limiter) - before <= expired + 2 * attempts);
        let counts = limiter.counts.lock().unwrap();
        assert_eq!(counts.users.entries.len(), attempts as usize);
        consistent(&counts.sessions);
        consistent(&counts.users);
    }
}
