use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{Notify, watch};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub per_session: usize,
    pub per_user: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Session,
    User,
    Full,
    Closing,
}

impl Refusal {
    pub fn label(self) -> &'static str {
        match self {
            Refusal::Session => "session",
            Refusal::User => "user",
            Refusal::Full => "full",
            Refusal::Closing => "closing",
        }
    }
}

struct Entry {
    id: u64,
    session_id: Uuid,
    wake: Arc<Notify>,
}

#[derive(Default)]
struct Registry {
    next: u64,
    total: usize,
    closing: bool,
    users: HashMap<Uuid, Vec<Entry>>,
}

pub struct Hub {
    limits: Limits,
    registry: Mutex<Registry>,
    open: watch::Sender<usize>,
    closing: watch::Sender<bool>,
}

pub struct Subscription {
    hub: Arc<Hub>,
    user_id: Uuid,
    id: u64,
    wake: Arc<Notify>,
}

impl Subscription {
    pub fn wake(&self) -> Arc<Notify> {
        self.wake.clone()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub.leave(self.user_id, self.id);
    }
}

impl Hub {
    pub fn new(limits: Limits) -> Hub {
        Hub {
            limits,
            registry: Mutex::new(Registry::default()),
            open: watch::Sender::new(0),
            closing: watch::Sender::new(false),
        }
    }

    fn registry(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn admit(
        self: &Arc<Hub>,
        user_id: Uuid,
        session_id: Uuid,
    ) -> Result<Subscription, Refusal> {
        let mut registry = self.registry();
        if registry.closing {
            return Err(Refusal::Closing);
        }
        if registry.total >= self.limits.total {
            return Err(Refusal::Full);
        }
        let entries = registry.users.get(&user_id).map_or(&[][..], Vec::as_slice);
        if entries.len() >= self.limits.per_user {
            return Err(Refusal::User);
        }
        let same_session = entries
            .iter()
            .filter(|entry| entry.session_id == session_id)
            .count();
        if same_session >= self.limits.per_session {
            return Err(Refusal::Session);
        }
        registry.next += 1;
        let id = registry.next;
        let wake = Arc::new(Notify::new());
        registry.users.entry(user_id).or_default().push(Entry {
            id,
            session_id,
            wake: wake.clone(),
        });
        registry.total += 1;
        self.open.send_replace(registry.total);
        Ok(Subscription {
            hub: self.clone(),
            user_id,
            id,
            wake,
        })
    }

    fn leave(&self, user_id: Uuid, id: u64) {
        let mut registry = self.registry();
        let Some(entries) = registry.users.get_mut(&user_id) else {
            return;
        };
        let before = entries.len();
        entries.retain(|entry| entry.id != id);
        let removed = before - entries.len();
        if entries.is_empty() {
            registry.users.remove(&user_id);
        }
        registry.total -= removed;
        self.open.send_replace(registry.total);
    }

    pub fn wake(&self, user_id: Uuid) {
        let registry = self.registry();
        if let Some(entries) = registry.users.get(&user_id) {
            for entry in entries {
                entry.wake.notify_one();
            }
        }
    }

    pub fn wake_all(&self) {
        let registry = self.registry();
        for entry in registry.users.values().flatten() {
            entry.wake.notify_one();
        }
    }

    pub fn open(&self) -> usize {
        *self.open.borrow()
    }

    pub fn closing(&self) -> watch::Receiver<bool> {
        self.closing.subscribe()
    }

    pub async fn close(&self, timeout: std::time::Duration) -> bool {
        self.registry().closing = true;
        self.closing.send_replace(true);
        let mut open = self.open.subscribe();
        tokio::time::timeout(timeout, open.wait_for(|count| *count == 0))
            .await
            .is_ok_and(|waited| waited.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub(per_session: usize, per_user: usize, total: usize) -> Arc<Hub> {
        Arc::new(Hub::new(Limits {
            per_session,
            per_user,
            total,
        }))
    }

    #[test]
    fn each_limit_refuses_one_connection_over_it_and_leaving_frees_the_slot() {
        let hub = hub(1, 2, 3);
        let (ada, bob) = (Uuid::now_v7(), Uuid::now_v7());
        let (first, second, third) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let held = hub.admit(ada, first).unwrap();
        assert_eq!(hub.admit(ada, first).err(), Some(Refusal::Session));
        let _other = hub.admit(ada, second).unwrap();
        assert_eq!(hub.admit(ada, third).err(), Some(Refusal::User));
        let _bob = hub.admit(bob, third).unwrap();
        assert_eq!(hub.admit(bob, Uuid::now_v7()).err(), Some(Refusal::Full));
        assert_eq!(hub.open(), 3);
        drop(held);
        assert_eq!(hub.open(), 2);
        assert!(hub.admit(ada, first).is_ok());
    }

    #[tokio::test]
    async fn a_wake_reaches_only_the_connections_of_its_user() {
        let hub = hub(2, 2, 10);
        let (ada, bob) = (Uuid::now_v7(), Uuid::now_v7());
        let ada_conn = hub.admit(ada, Uuid::now_v7()).unwrap();
        let bob_conn = hub.admit(bob, Uuid::now_v7()).unwrap();
        hub.wake(ada);
        let quick = std::time::Duration::from_millis(50);
        assert!(
            tokio::time::timeout(quick, ada_conn.wake().notified())
                .await
                .is_ok()
        );
        assert!(
            tokio::time::timeout(quick, bob_conn.wake().notified())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn closing_refuses_new_connections_and_waits_for_the_open_ones() {
        let hub = hub(2, 2, 10);
        let held = hub.admit(Uuid::now_v7(), Uuid::now_v7()).unwrap();
        let short = std::time::Duration::from_millis(50);
        assert!(!hub.close(short).await);
        assert_eq!(
            hub.admit(Uuid::now_v7(), Uuid::now_v7()).err(),
            Some(Refusal::Closing)
        );
        assert!(*hub.closing().borrow());
        drop(held);
        assert!(hub.close(short).await);
    }
}
