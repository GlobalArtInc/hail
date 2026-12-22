mod check;
mod disk;
mod entry;
mod fetch;
mod memory;

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::auth::{Clock, Session};
use crate::avatar::disk::Disk;
use crate::avatar::entry::{Body, Entry};
use crate::avatar::fetch::Answer;
use crate::avatar::memory::{Found, Memory};

pub use crate::avatar::check::{TOKEN_CHARS, USER_ID_CHARS, is_token, is_user_id};
pub use crate::avatar::disk::{BLOCK_BYTES, DIR_NAME};

pub const MAX_IMAGE_BYTES: usize = 256 * 1024;
pub const MEMORY_ENTRIES: usize = 256;
pub const DISK_BYTES: u64 = 20 * 1024 * 1024;
pub const NEGATIVE_TTL: Duration = Duration::from_secs(60);
pub const FAILURE_BACKOFF: Duration = Duration::from_secs(60);
pub const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(10);
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);
const FETCH_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarLimits {
    pub memory_entries: usize,
    pub disk_bytes: u64,
}

impl Default for AvatarLimits {
    fn default() -> AvatarLimits {
        AvatarLimits {
            memory_entries: MEMORY_ENTRIES,
            disk_bytes: DISK_BYTES,
        }
    }
}

struct Bound {
    session: Session,
    origin: String,
    origin_key: [u8; 32],
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FlightKey {
    user_id: String,
    token: String,
}

struct Flight {
    id: u64,
    outcome: watch::Receiver<Option<Found>>,
}

struct State {
    epoch: u64,
    bound: Option<Arc<Bound>>,
    memory: Memory,
    flights: HashMap<FlightKey, Flight>,
    next_flight: u64,
    blocked: Option<(u64, u64)>,
}

impl State {
    fn reset(&mut self, bound: Option<Arc<Bound>>) {
        self.epoch += 1;
        self.bound = bound;
        self.memory.clear();
        self.flights.clear();
        self.blocked = None;
    }
}

struct Inner {
    runtime: Handle,
    clock: Arc<dyn Clock>,
    disk: Option<Arc<Disk>>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct Avatars {
    inner: Arc<Inner>,
}

impl fmt::Debug for Avatars {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Avatars")
            .field("disk", &self.inner.disk.is_some())
            .finish_non_exhaustive()
    }
}

enum Start {
    Done(Found),
    Wait(watch::Receiver<Option<Found>>),
}

struct Landing {
    inner: Arc<Inner>,
    key: FlightKey,
    id: u64,
    epoch: u64,
    outcome: watch::Sender<Option<Found>>,
}

impl Landing {
    fn leave(&self, state: &mut State) {
        if state
            .flights
            .get(&self.key)
            .is_some_and(|flight| flight.id == self.id)
        {
            state.flights.remove(&self.key);
        }
    }

    fn land(self, found: Found) {
        let found = {
            let mut state = self.inner.state();
            self.leave(&mut state);
            found.filter(|_| state.epoch == self.epoch)
        };
        self.outcome.send_replace(Some(found));
    }
}

impl Drop for Landing {
    fn drop(&mut self) {
        self.leave(&mut self.inner.state());
    }
}

fn millis(wait: Duration) -> u64 {
    u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
}

impl Avatars {
    pub fn new(
        runtime: Handle,
        clock: Arc<dyn Clock>,
        cache_dir: Option<&Path>,
        limits: AvatarLimits,
    ) -> Avatars {
        Avatars {
            inner: Arc::new(Inner {
                runtime,
                clock,
                disk: cache_dir.map(|dir| Arc::new(Disk::new(dir, limits.disk_bytes))),
                state: Mutex::new(State {
                    epoch: 0,
                    bound: None,
                    memory: Memory::new(limits.memory_entries),
                    flights: HashMap::new(),
                    next_flight: 0,
                    blocked: None,
                }),
            }),
        }
    }

    pub fn bind(&self, session: Session) {
        let origin = session.issuer().url().origin().ascii_serialization();
        let bound = Bound {
            origin_key: check::origin_key(&origin),
            origin,
            session,
        };
        self.inner.state().reset(Some(Arc::new(bound)));
    }

    pub fn wipe(&self) -> impl Future<Output = bool> + Send + 'static {
        self.inner.state().reset(None);
        let wiping = self.inner.disk.clone().map(|disk| {
            disk.ask_wipe();
            self.inner.runtime.spawn_blocking(move || disk.wipe())
        });
        async move {
            let Some(task) = wiping else {
                return true;
            };
            match task.await {
                Ok(complete) => complete,
                Err(_) => {
                    tracing::warn!("the avatar cache wipe stopped before it finished");
                    false
                }
            }
        }
    }

    pub async fn get(&self, user_id: &str, token: &str) -> Option<Arc<[u8]>> {
        if token.is_empty() || !is_token(token) || !is_user_id(user_id) {
            return None;
        }
        let mut waiting = match self.inner.start(user_id, token) {
            Start::Done(found) => return found,
            Start::Wait(waiting) => waiting,
        };
        match waiting.wait_for(Option::is_some).await {
            Ok(outcome) => outcome.clone().flatten(),
            Err(_) => None,
        }
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now_ms(&self) -> u64 {
        self.clock
            .wall()
            .duration_since(UNIX_EPOCH)
            .map_or(0, millis)
    }

    fn start(self: &Arc<Self>, user_id: &str, token: &str) -> Start {
        let now = self.now_ms();
        let mut state = self.state();
        let Some(bound) = state.bound.clone() else {
            return Start::Done(None);
        };
        if let Some(found) = state.memory.answer(user_id, token, now) {
            return Start::Done(found);
        }
        let key = FlightKey {
            user_id: user_id.to_owned(),
            token: token.to_owned(),
        };
        if let Some(flight) = state.flights.get(&key) {
            return Start::Wait(flight.outcome.clone());
        }
        let (sender, receiver) = watch::channel(None);
        state.next_flight += 1;
        let id = state.next_flight;
        state.flights.insert(
            key.clone(),
            Flight {
                id,
                outcome: receiver.clone(),
            },
        );
        let epoch = state.epoch;
        drop(state);
        let inner = Arc::clone(self);
        self.runtime.spawn(async move {
            let landing = Landing {
                inner: Arc::clone(&inner),
                key,
                id,
                epoch,
                outcome: sender,
            };
            let found = inner.resolve(&bound, epoch, &landing.key).await;
            landing.land(found);
        });
        Start::Wait(receiver)
    }

    async fn resolve(self: &Arc<Self>, bound: &Arc<Bound>, epoch: u64, key: &FlightKey) -> Found {
        let held = {
            let mut state = self.state();
            if state.epoch != epoch {
                return None;
            }
            if let Some(found) = state.memory.answer(&key.user_id, &key.token, self.now_ms()) {
                return found;
            }
            state.memory.entry(&key.user_id).cloned()
        };
        let held = match held {
            Some(entry) => Some(entry),
            None => self.load(bound, epoch, &key.user_id).await,
        };
        let same = held.filter(|entry| entry.token == key.token);
        let now = self.now_ms();
        if let Some(entry) = same.as_ref().filter(|entry| entry.fresh(now)) {
            return entry.found();
        }
        if self.blocked(now) {
            return same.and_then(|entry| entry.found());
        }
        let url = fetch::url_for(bound.session.issuer().url(), &key.user_id, &key.token)?;
        let tag = same
            .as_ref()
            .filter(|entry| matches!(entry.body, Body::Image(_)))
            .and_then(|entry| entry.etag.clone());
        let fetched = fetch::fetch(&bound.session, &url, tag.as_deref());
        let answer = tokio::time::timeout(FETCH_TIMEOUT, fetched)
            .await
            .unwrap_or(Answer::Failed);
        self.settle(bound, epoch, key, same, answer).await
    }

    async fn load(&self, bound: &Arc<Bound>, epoch: u64, user_id: &str) -> Option<Entry> {
        let disk = self.disk.clone()?;
        let origin_key = bound.origin_key;
        let name = check::file_name(&bound.origin, user_id);
        let read = self
            .runtime
            .spawn_blocking(move || disk.read(&origin_key, &name))
            .await;
        let entry = match read {
            Ok(entry) => entry?,
            Err(_) => {
                tracing::warn!("an avatar cache read stopped before it finished");
                return None;
            }
        };
        let mut state = self.state();
        if state.epoch != epoch {
            return None;
        }
        state.memory.put(user_id, entry.clone());
        Some(entry)
    }

    fn blocked(&self, now: u64) -> bool {
        self.state()
            .blocked
            .is_some_and(|(since, until)| since <= now && now < until)
    }

    fn block(&self, epoch: u64, now: u64, asked: Option<Duration>) {
        let wait = asked.unwrap_or(DEFAULT_RETRY_AFTER).min(MAX_RETRY_AFTER);
        let until = now.saturating_add(millis(wait));
        let mut state = self.state();
        if state.epoch != epoch {
            return;
        }
        let until = match state.blocked {
            Some((since, current)) if since <= now => current.max(until),
            _ => until,
        };
        state.blocked = Some((now, until));
    }

    fn fail(&self, epoch: u64, key: &FlightKey, now: u64, backoff: Duration) {
        let mut state = self.state();
        if state.epoch == epoch {
            let until = now.saturating_add(millis(backoff));
            state.memory.fail(&key.user_id, &key.token, now, until);
        }
    }

    async fn settle(
        self: &Arc<Self>,
        bound: &Arc<Bound>,
        epoch: u64,
        key: &FlightKey,
        same: Option<Entry>,
        answer: Answer,
    ) -> Found {
        let now = self.now_ms();
        let entry = |etag, max_age_secs, body| Entry {
            token: key.token.clone(),
            etag,
            stored_at_ms: now,
            max_age_secs,
            body,
        };
        let negative = NEGATIVE_TTL.as_secs();
        let (kept, store) = match answer {
            Answer::Image {
                bytes,
                etag,
                max_age,
                store,
            } => (entry(etag, max_age, Body::Image(bytes)), store),
            Answer::Unchanged {
                etag,
                max_age,
                store,
            } => match same {
                Some(Entry {
                    etag: held,
                    body: Body::Image(bytes),
                    ..
                }) => (entry(etag.or(held), max_age, Body::Image(bytes)), store),
                _ => (entry(None, negative, Body::Absent), true),
            },
            Answer::Missing {
                max_age,
                store: true,
            } => (entry(None, max_age, Body::Absent), true),
            Answer::Missing { store: false, .. } => {
                self.fail(epoch, key, now, NEGATIVE_TTL);
                return None;
            }
            Answer::Refused => (entry(None, negative, Body::Absent), true),
            Answer::Limited { retry_after } => {
                self.block(epoch, now, retry_after);
                return same.and_then(|entry| entry.found());
            }
            Answer::Failed => {
                self.fail(epoch, key, now, FAILURE_BACKOFF);
                return same.and_then(|entry| entry.found());
            }
            Answer::Ended => return None,
        };
        let found = kept.found();
        if store {
            self.keep(bound, epoch, &key.user_id, kept).await;
        }
        found
    }

    async fn keep(self: &Arc<Self>, bound: &Arc<Bound>, epoch: u64, user_id: &str, entry: Entry) {
        {
            let mut state = self.state();
            if state.epoch != epoch {
                return;
            }
            state.memory.put(user_id, entry.clone());
        }
        let Some(disk) = self.disk.clone() else {
            return;
        };
        let inner = Arc::clone(self);
        let origin_key = bound.origin_key;
        let name = check::file_name(&bound.origin, user_id);
        let written = self
            .runtime
            .spawn_blocking(move || {
                disk.write(&origin_key, &name, &entry, || inner.state().epoch == epoch);
            })
            .await;
        if written.is_err() {
            tracing::warn!("an avatar cache write stopped before it finished");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::TryLockError;
    use std::task::{Context, Poll, Wake, Waker};

    use super::*;
    use crate::auth::ManualClock;

    struct Witness {
        inner: Arc<Inner>,
        key: FlightKey,
        seen: Mutex<Vec<Option<bool>>>,
    }

    impl Wake for Witness {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            let flying = match self.inner.state.try_lock() {
                Ok(state) => Some(state.flights.contains_key(&self.key)),
                Err(TryLockError::Poisoned(_) | TryLockError::WouldBlock) => None,
            };
            self.seen.lock().unwrap().push(flying);
        }
    }

    struct Flying {
        _runtime: tokio::runtime::Runtime,
        landing: Landing,
        outcome: watch::Receiver<Option<Found>>,
        witness: Arc<Witness>,
    }

    fn flying() -> Flying {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let avatars = Avatars::new(
            runtime.handle().clone(),
            Arc::new(ManualClock::new()),
            None,
            AvatarLimits::default(),
        );
        let inner = avatars.inner;
        let key = FlightKey {
            user_id: "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e".to_owned(),
            token: "h0123456789abcdef".to_owned(),
        };
        let (sender, outcome) = watch::channel(None);
        inner.state().flights.insert(
            key.clone(),
            Flight {
                id: 1,
                outcome: outcome.clone(),
            },
        );
        let witness = Arc::new(Witness {
            inner: Arc::clone(&inner),
            key: key.clone(),
            seen: Mutex::new(Vec::new()),
        });
        let landing = Landing {
            inner,
            key,
            id: 1,
            epoch: 0,
            outcome: sender,
        };
        Flying {
            _runtime: runtime,
            landing,
            outcome,
            witness,
        }
    }

    struct Released {
        woke: Poll<bool>,
        seen: Vec<Option<bool>>,
        outcome: Option<Found>,
    }

    fn released(flight: Flying, end: impl FnOnce(Landing)) -> Released {
        let Flying {
            _runtime,
            landing,
            mut outcome,
            witness,
        } = flight;
        let waker = Waker::from(Arc::clone(&witness));
        let mut context = Context::from_waker(&waker);
        let woke = {
            let mut changed = pin!(outcome.changed());
            assert!(changed.as_mut().poll(&mut context).is_pending());
            end(landing);
            changed
                .as_mut()
                .poll(&mut context)
                .map(|result| result.is_ok())
        };
        assert!(witness.inner.state().flights.is_empty());
        let seen = witness.seen.lock().unwrap().clone();
        let outcome = outcome.borrow().clone();
        Released {
            woke,
            seen,
            outcome,
        }
    }

    #[test]
    fn a_flight_leaves_the_map_before_its_waiters_can_see_the_answer() {
        let picture: Arc<[u8]> = Arc::from(&[0xFF, 0xD8, 0xFF, 0xE0][..]);
        let given = Some(Arc::clone(&picture));
        let released = released(flying(), move |landing| landing.land(given));
        assert_eq!(released.woke, Poll::Ready(true));
        assert_eq!(released.seen, [Some(false)]);
        assert_eq!(released.outcome, Some(Some(picture)));
    }

    #[test]
    fn a_flight_dropped_without_an_answer_leaves_the_map_before_its_waiters_are_released() {
        let released = released(flying(), drop);
        assert_eq!(released.woke, Poll::Ready(false));
        assert_eq!(released.seen, [Some(false)]);
        assert_eq!(released.outcome, None);
    }
}
