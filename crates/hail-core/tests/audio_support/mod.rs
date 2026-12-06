#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use hail_core::audio::{
    AudioBackend, AudioDeviceId, AudioError, AudioRole, AudioRouteSink, DeviceInfo, DeviceList,
    DeviceWatch, HotPlug, RouteError, RouteTarget,
};
use hail_core::{CoreEvent, EventSubscription};
use tokio::sync::mpsc;

pub const WAIT: Duration = Duration::from_secs(5);
pub const QUIET: Duration = Duration::from_millis(300);

pub fn id(text: &str) -> AudioDeviceId {
    AudioDeviceId::new(text)
}

pub fn device(text: &str, name: &str, input: bool, output: bool) -> DeviceInfo {
    DeviceInfo {
        id: id(text),
        name: name.to_owned(),
        input,
        output,
    }
}

pub fn office() -> DeviceList {
    DeviceList {
        devices: vec![
            device("builtin-mic", "MacBook Pro Microphone", true, false),
            device("builtin-speakers", "MacBook Pro Speakers", false, true),
            device("headset", "Evolve 65", true, true),
            device("display", "LG Display", false, true),
        ],
        default_input: Some(id("builtin-mic")),
        default_output: Some(id("builtin-speakers")),
    }
}

pub fn named(name: &str) -> RouteTarget {
    RouteTarget::Device {
        name: name.to_owned(),
    }
}

#[derive(Default)]
struct Gate {
    closed: Mutex<bool>,
    opened: Condvar,
    entered: Mutex<usize>,
    arrived: Condvar,
}

#[derive(Default)]
struct FakeState {
    list: DeviceList,
    failing: bool,
    listener: Option<HotPlug>,
    threads: Vec<String>,
}

pub struct FakeBackend {
    state: Mutex<FakeState>,
    gate: Gate,
    watching: Arc<AtomicBool>,
}

struct Watching(Arc<AtomicBool>);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl FakeBackend {
    pub fn new(list: DeviceList) -> Arc<FakeBackend> {
        Arc::new(FakeBackend {
            state: Mutex::new(FakeState {
                list,
                ..FakeState::default()
            }),
            gate: Gate::default(),
            watching: Arc::new(AtomicBool::new(false)),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn change(&self, edit: impl FnOnce(&mut DeviceList)) {
        edit(&mut self.lock().list);
        self.hot_plug();
    }

    pub fn unplug(&self, text: &str) {
        self.change(|list| list.devices.retain(|device| device.id.as_str() != text));
    }

    pub fn hot_plug(&self) {
        let listener = self.lock().listener.clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    pub fn fail(&self, failing: bool) {
        self.lock().failing = failing;
        self.hot_plug();
    }

    pub fn close_gate(&self) {
        *self
            .gate
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
    }

    pub fn open_gate(&self) {
        *self
            .gate
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = false;
        self.gate.opened.notify_all();
    }

    pub fn wait_inside(&self, count: usize) -> bool {
        let entered = self
            .gate
            .entered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (entered, timeout) = self
            .gate
            .arrived
            .wait_timeout_while(entered, WAIT, |entered| *entered < count)
            .unwrap_or_else(PoisonError::into_inner);
        drop(entered);
        !timeout.timed_out()
    }

    pub fn listing_threads(&self) -> Vec<String> {
        self.lock().threads.clone()
    }

    pub fn watching(&self) -> bool {
        self.watching.load(Ordering::SeqCst)
    }
}

impl AudioBackend for FakeBackend {
    fn devices(&self) -> Result<DeviceList, AudioError> {
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        self.lock().threads.push(thread);
        *self
            .gate
            .entered
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += 1;
        self.gate.arrived.notify_all();
        let closed = self
            .gate
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        drop(
            self.gate
                .opened
                .wait_while(closed, |closed| *closed)
                .unwrap_or_else(PoisonError::into_inner),
        );
        let state = self.lock();
        if state.failing {
            return Err(AudioError::Platform {
                operation: "listing audio devices",
                status: -1,
            });
        }
        Ok(state.list.clone())
    }

    fn watch(&self, changed: HotPlug) -> Result<DeviceWatch, AudioError> {
        self.lock().listener = Some(changed);
        self.watching.store(true, Ordering::SeqCst);
        Ok(DeviceWatch::new(Watching(Arc::clone(&self.watching))))
    }
}

#[derive(Default)]
struct Hold {
    armed: bool,
    holding: bool,
}

pub struct FakeSink {
    sent: mpsc::UnboundedSender<(AudioRole, RouteTarget)>,
    replies: Mutex<VecDeque<Result<(), RouteError>>>,
    hold: Mutex<Hold>,
    held: Condvar,
}

impl FakeSink {
    pub fn new() -> (
        Arc<FakeSink>,
        mpsc::UnboundedReceiver<(AudioRole, RouteTarget)>,
    ) {
        let (sent, received) = mpsc::unbounded_channel();
        let sink = Arc::new(FakeSink {
            sent,
            replies: Mutex::new(VecDeque::new()),
            hold: Mutex::new(Hold::default()),
            held: Condvar::new(),
        });
        (sink, received)
    }

    pub fn reply_next(&self, reply: Result<(), RouteError>) {
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(reply);
    }

    pub fn hold_next_route(&self) {
        self.hold_state().armed = true;
    }

    pub fn wait_holding(&self) -> bool {
        let (hold, timeout) = self
            .held
            .wait_timeout_while(self.hold_state(), WAIT, |hold| !hold.holding)
            .unwrap_or_else(PoisonError::into_inner);
        drop(hold);
        !timeout.timed_out()
    }

    pub fn release(&self) {
        self.hold_state().holding = false;
        self.held.notify_all();
    }

    fn hold_state(&self) -> std::sync::MutexGuard<'_, Hold> {
        self.hold.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AudioRouteSink for FakeSink {
    fn route(&self, role: AudioRole, target: &RouteTarget) -> Result<(), RouteError> {
        let mut hold = self.hold_state();
        if hold.armed {
            hold.armed = false;
            hold.holding = true;
            self.held.notify_all();
            hold = self
                .held
                .wait_timeout_while(hold, WAIT, |hold| hold.holding)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            hold.holding = false;
        }
        drop(hold);
        let reply = self
            .replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or(Ok(()));
        self.sent
            .send((role, target.clone()))
            .expect("the test holds the receiver");
        reply
    }
}

pub async fn routes(
    received: &mut mpsc::UnboundedReceiver<(AudioRole, RouteTarget)>,
    count: usize,
) -> Vec<(AudioRole, RouteTarget)> {
    let mut seen = Vec::new();
    while seen.len() < count {
        let route = tokio::time::timeout(WAIT, received.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for a route; saw {seen:?}"))
            .expect("the sink is alive");
        seen.push(route);
    }
    seen
}

pub async fn no_routes(received: &mut mpsc::UnboundedReceiver<(AudioRole, RouteTarget)>) {
    if let Ok(route) = tokio::time::timeout(QUIET, received.recv()).await {
        panic!("unexpected route {route:?}");
    }
}

pub async fn events_until(
    subscription: &mut EventSubscription,
    wanted: impl Fn(&CoreEvent) -> bool,
) -> Vec<CoreEvent> {
    let mut seen = Vec::new();
    loop {
        let event = tokio::time::timeout(WAIT, subscription.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for a core event; saw {seen:?}"))
            .expect("the core is running");
        let done = wanted(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}
