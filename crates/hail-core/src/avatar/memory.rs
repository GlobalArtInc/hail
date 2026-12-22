use std::collections::HashMap;
use std::sync::Arc;

use crate::avatar::entry::Entry;

pub(crate) type Found = Option<Arc<[u8]>>;

struct Failure {
    token: String,
    since_ms: u64,
    until_ms: u64,
}

struct Slot {
    entry: Option<Entry>,
    failure: Option<Failure>,
    used: u64,
}

pub(crate) struct Memory {
    capacity: usize,
    slots: HashMap<String, Slot>,
    tick: u64,
}

impl Memory {
    pub(crate) fn new(capacity: usize) -> Memory {
        Memory {
            capacity: capacity.max(1),
            slots: HashMap::new(),
            tick: 0,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    pub(crate) fn answer(&mut self, user_id: &str, token: &str, now_ms: u64) -> Option<Found> {
        let used = self.next_tick();
        let slot = self.slots.get_mut(user_id)?;
        slot.used = used;
        let same = slot.entry.as_ref().filter(|entry| entry.token == token);
        if let Some(entry) = same
            && entry.fresh(now_ms)
        {
            return Some(entry.found());
        }
        let failed = slot.failure.as_ref().is_some_and(|failure| {
            failure.token == token && failure.since_ms <= now_ms && now_ms < failure.until_ms
        });
        failed.then(|| same.and_then(Entry::found))
    }

    pub(crate) fn entry(&self, user_id: &str) -> Option<&Entry> {
        self.slots.get(user_id)?.entry.as_ref()
    }

    fn slot(&mut self, user_id: &str) -> &mut Slot {
        let used = self.next_tick();
        if !self.slots.contains_key(user_id) {
            while self.slots.len() >= self.capacity {
                let Some(oldest) = self
                    .slots
                    .iter()
                    .min_by_key(|(_, slot)| slot.used)
                    .map(|(key, _)| key.clone())
                else {
                    break;
                };
                self.slots.remove(&oldest);
            }
        }
        let slot = self.slots.entry(user_id.to_owned()).or_insert(Slot {
            entry: None,
            failure: None,
            used,
        });
        slot.used = used;
        slot
    }

    pub(crate) fn put(&mut self, user_id: &str, entry: Entry) {
        let slot = self.slot(user_id);
        slot.entry = Some(entry);
        slot.failure = None;
    }

    pub(crate) fn fail(&mut self, user_id: &str, token: &str, since_ms: u64, until_ms: u64) {
        self.slot(user_id).failure = Some(Failure {
            token: token.to_owned(),
            since_ms,
            until_ms,
        });
    }

    pub(crate) fn clear(&mut self) {
        self.slots.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::entry::Body;

    const TOKEN: &str = "h0123456789abcdef";

    fn entry(max_age_secs: u64) -> Entry {
        Entry {
            token: TOKEN.to_owned(),
            etag: None,
            stored_at_ms: 0,
            max_age_secs,
            body: Body::Image(Arc::from(&[0xFF, 0xD8, 0xFF][..])),
        }
    }

    #[test]
    fn the_least_recently_used_user_leaves_when_the_memory_is_full() {
        let mut memory = Memory::new(2);
        memory.put("a", entry(60));
        memory.put("b", entry(60));
        assert!(memory.answer("a", TOKEN, 0).is_some());
        memory.put("c", entry(60));
        assert_eq!(memory.len(), 2);
        assert!(memory.answer("a", TOKEN, 0).is_some());
        assert!(memory.answer("c", TOKEN, 0).is_some());
        assert!(memory.answer("b", TOKEN, 0).is_none());
    }

    #[test]
    fn a_fresh_entry_answers_only_its_own_token() {
        let mut memory = Memory::new(4);
        memory.put("a", entry(60));
        assert!(memory.answer("a", TOKEN, 59_999).unwrap().is_some());
        assert!(memory.answer("a", "h1111111111111111", 0).is_none());
        assert!(memory.answer("a", TOKEN, 60_000).is_none());
    }

    #[test]
    fn a_recent_failure_answers_with_the_stale_bytes_of_the_same_token_until_it_ends() {
        let mut memory = Memory::new(4);
        memory.put("a", entry(0));
        memory.fail("a", TOKEN, 100, 200);
        assert!(memory.answer("a", TOKEN, 150).unwrap().is_some());
        assert_eq!(memory.answer("a", "h1111111111111111", 150), None);
        assert_eq!(memory.answer("a", TOKEN, 200), None);
        assert_eq!(memory.answer("a", TOKEN, 99), None);
        memory.fail("b", TOKEN, 100, 200);
        assert_eq!(memory.answer("b", TOKEN, 150), Some(None));
    }
}
