use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::Notify;

use super::resolve::{Resolved, resolve};
use super::{
    AudioBackend, AudioError, AudioRole, AudioRouteSink, AudioSnapshot, DeviceChoice, DeviceList,
    DeviceWatch, ListedDevice, RoleState, RouteError, RouteTarget,
};
use crate::error::CoreError;
use crate::events::{CoreEvent, EventBus};

const RETRY_DELAY: Duration = Duration::from_millis(100);

#[derive(Default)]
struct State {
    list: Option<DeviceList>,
    available: Option<bool>,
    error: Option<AudioError>,
    choices: [DeviceChoice; 3],
    resolved: [Option<Resolved>; 3],
    applied: [Option<Resolved>; 3],
    refused: [Option<Resolved>; 3],
}

struct Shared {
    state: Mutex<State>,
    wake: Notify,
    closed: AtomicBool,
    bus: EventBus,
    backend: Arc<dyn AudioBackend>,
    sink: Arc<dyn AudioRouteSink>,
}

struct Running {
    shared: Arc<Shared>,
    _watch: DeviceWatch,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        self.shared.wake.notify_one();
    }
}

#[derive(Default)]
pub(crate) struct AudioSlot {
    current: Mutex<Weak<Running>>,
    lease: Arc<tokio::sync::Mutex<()>>,
}

impl AudioSlot {
    pub(crate) fn start(
        &self,
        handle: &Handle,
        bus: EventBus,
        backend: Arc<dyn AudioBackend>,
        sink: Arc<dyn AudioRouteSink>,
    ) -> Result<AudioDevices, CoreError> {
        let mut slot = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.strong_count() > 0 {
            return Err(CoreError::AudioAlreadyStarted);
        }
        let devices = AudioDevices::start(handle, Arc::clone(&self.lease), bus, backend, sink)?;
        *slot = Arc::downgrade(&devices.running);
        Ok(devices)
    }
}

#[derive(Clone)]
pub struct AudioDevices {
    running: Arc<Running>,
}

impl fmt::Debug for AudioDevices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioDevices").finish_non_exhaustive()
    }
}

impl AudioDevices {
    fn start(
        handle: &Handle,
        lease: Arc<tokio::sync::Mutex<()>>,
        bus: EventBus,
        backend: Arc<dyn AudioBackend>,
        sink: Arc<dyn AudioRouteSink>,
    ) -> Result<AudioDevices, CoreError> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Notify::new(),
            closed: AtomicBool::new(false),
            bus,
            backend,
            sink,
        });
        let weak = Arc::downgrade(&shared);
        let watch = shared.backend.watch(Arc::new(move || {
            if let Some(shared) = weak.upgrade() {
                shared.wake.notify_one();
            }
        }))?;
        handle.spawn(run(Arc::clone(&shared), lease));
        Ok(AudioDevices {
            running: Arc::new(Running {
                shared,
                _watch: watch,
            }),
        })
    }

    pub fn snapshot(&self) -> AudioSnapshot {
        let state = self.running.shared.lock();
        let listed = |role: AudioRole| -> Vec<ListedDevice> {
            let Some(list) = &state.list else {
                return Vec::new();
            };
            let default = list.default_device(role);
            list.devices
                .iter()
                .filter(|device| device.serves(role))
                .map(|device| ListedDevice {
                    id: device.id.clone(),
                    name: device.name.clone(),
                    is_default: Some(&device.id) == default,
                })
                .collect()
        };
        let role_state = |role: AudioRole| {
            let index = role.index();
            let resolved = state.resolved[index].as_ref();
            RoleState {
                choice: state.choices[index].clone(),
                active: resolved.and_then(|resolved| resolved.active.clone()),
                fallback: resolved.is_some_and(|resolved| resolved.fallback),
            }
        };
        AudioSnapshot {
            available: state.available == Some(true),
            error: state.error.clone(),
            inputs: listed(AudioRole::Capture),
            outputs: listed(AudioRole::Playback),
            capture: role_state(AudioRole::Capture),
            playback: role_state(AudioRole::Playback),
            ring: role_state(AudioRole::Ring),
        }
    }

    pub fn select(&self, role: AudioRole, choice: DeviceChoice) -> Result<(), CoreError> {
        let shared = &self.running.shared;
        {
            let mut state = shared.lock();
            if let DeviceChoice::Device(id) = &choice {
                let known = state
                    .list
                    .as_ref()
                    .is_some_and(|list| list.find(id, role).is_some());
                if !known {
                    return Err(CoreError::UnknownAudioDevice);
                }
            }
            state.choices[role.index()] = choice;
        }
        shared.wake.notify_one();
        Ok(())
    }

    pub fn refresh(&self) {
        self.running.shared.wake.notify_one();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn pass(&self, listed: Result<DeviceList, AudioError>) -> bool {
        let mut events = Vec::new();
        let work = self.update(listed, &mut events);
        let mut retry = false;
        for (role, resolved) in work {
            match self.sink.route(role, &resolved.target) {
                Ok(()) => self.lock().applied[role.index()] = Some(resolved),
                Err(RouteError::Busy) => retry = true,
                Err(RouteError::Stopped) => {
                    self.lock().applied[role.index()] = Some(resolved);
                    events.push(CoreEvent::AudioRouteFailed { role });
                }
                Err(RouteError::Rejected) => {
                    events.push(CoreEvent::AudioRouteFailed { role });
                    retry |= self.refuse(role, resolved, &mut events);
                }
            }
        }
        for event in events {
            self.bus.publish(event);
        }
        retry
    }

    fn update(
        &self,
        listed: Result<DeviceList, AudioError>,
        events: &mut Vec<CoreEvent>,
    ) -> Vec<(AudioRole, Resolved)> {
        let mut state = self.lock();
        match listed {
            Ok(list) => {
                let list = list.sanitized();
                if state.available != Some(true) || state.list.as_ref() != Some(&list) {
                    events.push(CoreEvent::AudioDevicesChanged);
                }
                state.list = Some(list);
                state.available = Some(true);
                state.error = None;
            }
            Err(error) => {
                state.error = Some(error);
                if state.available != Some(false) {
                    events.push(CoreEvent::AudioDevicesUnavailable);
                }
                state.available = Some(false);
            }
        }
        let mut work = Vec::new();
        for role in AudioRole::ALL {
            let index = role.index();
            let mut wanted = resolve(role, &state.choices[index], state.list.as_ref());
            if state.refused[index].as_ref() == Some(&wanted) {
                wanted = Resolved::system_default(role, state.list.as_ref(), true);
            } else {
                state.refused[index] = None;
            }
            if let Some(previous) = &state.resolved[index]
                && previous != &wanted
            {
                events.push(CoreEvent::AudioRouteChanged { role });
            }
            state.resolved[index] = Some(wanted.clone());
            if state.applied[index].as_ref() != Some(&wanted) {
                work.push((role, wanted));
            }
        }
        work
    }

    fn refuse(&self, role: AudioRole, refused: Resolved, events: &mut Vec<CoreEvent>) -> bool {
        if refused.target == RouteTarget::SystemDefault {
            self.lock().applied[role.index()] = Some(refused);
            return false;
        }
        let fallback = {
            let mut state = self.lock();
            let index = role.index();
            let fallback = Resolved::system_default(role, state.list.as_ref(), true);
            state.refused[index] = Some(refused);
            state.resolved[index] = Some(fallback.clone());
            fallback
        };
        events.push(CoreEvent::AudioRouteChanged { role });
        match self.sink.route(role, &fallback.target) {
            Ok(()) | Err(RouteError::Stopped | RouteError::Rejected) => {
                self.lock().applied[role.index()] = Some(fallback);
                false
            }
            Err(RouteError::Busy) => true,
        }
    }
}

async fn run(shared: Arc<Shared>, lease: Arc<tokio::sync::Mutex<()>>) {
    let _lease = lease.lock_owned().await;
    loop {
        if shared.closed() {
            return;
        }
        let backend = Arc::clone(&shared.backend);
        let listed = tokio::task::spawn_blocking(move || backend.devices())
            .await
            .unwrap_or(Err(AudioError::BackendPanicked));
        if shared.closed() {
            return;
        }
        if shared.pass(listed) {
            tokio::select! {
                () = shared.wake.notified() => {}
                () = tokio::time::sleep(RETRY_DELAY) => {}
            }
        } else {
            shared.wake.notified().await;
        }
    }
}
