use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use hail_core::provisioning::{Sleep, Timer};

struct Clockwork {
    now: Instant,
    next: u64,
    sleepers: BTreeMap<u64, (Instant, Option<Waker>)>,
}

#[derive(Clone)]
pub struct ManualTimer {
    clockwork: Arc<Mutex<Clockwork>>,
}

struct ManualSleep {
    clockwork: Arc<Mutex<Clockwork>>,
    id: u64,
    deadline: Instant,
}

fn lock(clockwork: &Mutex<Clockwork>) -> MutexGuard<'_, Clockwork> {
    clockwork.lock().unwrap()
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
}

impl ManualTimer {
    pub fn armed(&self, after: Duration) -> bool {
        let clockwork = lock(&self.clockwork);
        let deadline = clockwork.now + after;
        clockwork
            .sleepers
            .values()
            .any(|(armed, _)| *armed == deadline)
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
