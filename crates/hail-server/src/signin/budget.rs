use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use uuid::Uuid;

pub const AUDITED_FAILURES_PER_MINUTE: u32 = 20;
const AUDIT_WINDOW: Duration = Duration::from_secs(60);
const AUDIT_CAPACITY: usize = 10_000;

#[derive(Default)]
pub(super) struct AuditBudget {
    entries: Mutex<HashMap<Uuid, (Instant, u32)>>,
}

impl AuditBudget {
    pub(super) fn allow(&self, user_id: Uuid, now: Instant) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if entries.len() >= AUDIT_CAPACITY && !entries.contains_key(&user_id) {
            entries.retain(|_, (started, _)| now.duration_since(*started) < AUDIT_WINDOW);
            if entries.len() >= AUDIT_CAPACITY {
                return false;
            }
        }
        let entry = entries.entry(user_id).or_insert((now, 0));
        if now.duration_since(entry.0) >= AUDIT_WINDOW {
            *entry = (now, 0);
        }
        if entry.1 >= AUDITED_FAILURES_PER_MINUTE {
            return false;
        }
        entry.1 += 1;
        true
    }
}
