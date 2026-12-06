use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use hail_core::provisioning::{
    AccountEngine, EngineFailure, EngineFuture, Line, SipCredentials, Sleep, Timer,
};
use zeroize::Zeroizing;

use super::lock;

#[derive(Debug, Clone)]
pub struct Registered {
    pub line: Line,
    pub auth_user: String,
    pub password: Zeroizing<String>,
}

pub struct FakeEngine {
    pub lines: Mutex<BTreeMap<String, Registered>>,
    pub history: Mutex<Vec<Registered>>,
    pub refusing: Mutex<BTreeSet<String>>,
    pub stuck: Mutex<BTreeSet<String>>,
    pub log: Arc<Mutex<Vec<String>>>,
}

impl FakeEngine {
    pub fn new(log: Arc<Mutex<Vec<String>>>) -> FakeEngine {
        FakeEngine {
            lines: Mutex::new(BTreeMap::new()),
            history: Mutex::new(Vec::new()),
            refusing: Mutex::new(BTreeSet::new()),
            stuck: Mutex::new(BTreeSet::new()),
            log,
        }
    }

    pub fn keys(&self) -> Vec<String> {
        lock(&self.lines).keys().cloned().collect()
    }

    pub fn password(&self, key: &str) -> Option<String> {
        lock(&self.lines)
            .get(key)
            .map(|registered| registered.password.as_str().to_owned())
    }
}

impl AccountEngine for FakeEngine {
    fn apply<'a>(
        &'a self,
        key: &'a str,
        line: &'a Line,
        credentials: SipCredentials,
    ) -> EngineFuture<'a> {
        Box::pin(async move {
            lock(&self.log).push(format!("apply {key}"));
            if lock(&self.refusing).contains(key) {
                return Err(EngineFailure("the engine refused the account".to_owned()));
            }
            let registered = Registered {
                line: line.clone(),
                auth_user: credentials.auth_user,
                password: Zeroizing::new(credentials.password.expose().to_owned()),
            };
            lock(&self.history).push(registered.clone());
            lock(&self.lines).insert(key.to_owned(), registered);
            Ok(())
        })
    }

    fn remove<'a>(&'a self, key: &'a str) -> EngineFuture<'a> {
        Box::pin(async move {
            lock(&self.log).push(format!("remove {key}"));
            if lock(&self.stuck).contains(key) {
                std::future::pending::<()>().await;
            }
            lock(&self.lines).remove(key);
            Ok(())
        })
    }
}

struct Clockwork {
    now: Instant,
    next: u64,
    sleepers: BTreeMap<u64, (Instant, Option<Waker>)>,
}

pub struct ManualTimer {
    clockwork: Arc<Mutex<Clockwork>>,
}

struct ManualSleep {
    clockwork: Arc<Mutex<Clockwork>>,
    id: u64,
    deadline: Instant,
}

impl Future for ManualSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut clockwork = lock(&self.clockwork);
        if clockwork.now >= self.deadline {
            clockwork.sleepers.remove(&self.id);
            return Poll::Ready(());
        }
        if let Some(entry) = clockwork.sleepers.get_mut(&self.id) {
            entry.1 = Some(cx.waker().clone());
        }
        Poll::Pending
    }
}

impl Drop for ManualSleep {
    fn drop(&mut self) {
        lock(&self.clockwork).sleepers.remove(&self.id);
    }
}

impl ManualTimer {
    pub fn new() -> ManualTimer {
        ManualTimer {
            clockwork: Arc::new(Mutex::new(Clockwork {
                now: Instant::now(),
                next: 0,
                sleepers: BTreeMap::new(),
            })),
        }
    }

    pub fn advance(&self, by: Duration) {
        let wakers: Vec<Waker> = {
            let mut clockwork = lock(&self.clockwork);
            clockwork.now += by;
            let now = clockwork.now;
            clockwork
                .sleepers
                .values_mut()
                .filter(|(deadline, _)| *deadline <= now)
                .filter_map(|(_, waker)| waker.take())
                .collect()
        };
        for waker in wakers {
            waker.wake();
        }
    }

    pub fn pending(&self) -> Vec<Duration> {
        let clockwork = lock(&self.clockwork);
        let mut left: Vec<Duration> = clockwork
            .sleepers
            .values()
            .map(|(deadline, _)| deadline.saturating_duration_since(clockwork.now))
            .collect();
        left.sort();
        left
    }
}

impl Timer for ManualTimer {
    fn now(&self) -> Instant {
        lock(&self.clockwork).now
    }

    fn sleep_until(&self, deadline: Instant) -> Sleep {
        let id = {
            let mut clockwork = lock(&self.clockwork);
            let id = clockwork.next;
            clockwork.next += 1;
            clockwork.sleepers.insert(id, (deadline, None));
            id
        };
        Box::pin(ManualSleep {
            clockwork: Arc::clone(&self.clockwork),
            id,
            deadline,
        })
    }
}
