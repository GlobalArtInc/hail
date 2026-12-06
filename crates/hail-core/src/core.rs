use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::oneshot;

use crate::audio::{AudioBackend, AudioDevices, AudioRouteSink, AudioSlot};
use crate::auth::{Clock, SystemClock};
use crate::diagnostics::Diagnostics;

use crate::error::CoreError;
use crate::events::{EventBus, EventSubscription};
use crate::history::{History, HistoryError, HistoryLimits};
use crate::plain_settings::PlainSettings;
use crate::provisioning::Registry;
use crate::store::Store;

const DATABASE_FILE: &str = "hail.db";
const LOG_DIR: &str = "logs";
const RUNTIME_WORKERS: usize = 2;
const RUNTIME_STOP_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_EVENT_BUFFER: usize = 65_536;

#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub data_dir: PathBuf,
    pub event_buffer: usize,
}

impl CoreConfig {
    pub const DEFAULT_EVENT_BUFFER: usize = 256;

    pub fn new(data_dir: impl Into<PathBuf>) -> CoreConfig {
        CoreConfig {
            data_dir: data_dir.into(),
            event_buffer: Self::DEFAULT_EVENT_BUFFER,
        }
    }
}

pub struct Core {
    runtime: Option<Runtime>,
    handle: Handle,
    store: Store,
    bus: EventBus,
    settings: PlainSettings,
    diagnostics: Diagnostics,
    provisioning: Registry,
    audio: AudioSlot,
    clock: Arc<dyn Clock>,
}

impl Core {
    pub fn start(config: CoreConfig) -> Result<Core, CoreError> {
        if config.event_buffer == 0 || config.event_buffer > MAX_EVENT_BUFFER {
            return Err(CoreError::InvalidConfig(
                "event_buffer must be between 1 and 65536",
            ));
        }
        if config.data_dir.as_os_str().is_empty() {
            return Err(CoreError::InvalidConfig("data_dir must not be empty"));
        }
        fs::create_dir_all(&config.data_dir).map_err(|source| CoreError::DataDir {
            path: config.data_dir.clone(),
            source,
        })?;
        let store = Store::open(&config.data_dir.join(DATABASE_FILE))?;
        let runtime = match Builder::new_multi_thread()
            .worker_threads(RUNTIME_WORKERS)
            .thread_name("hail-core")
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(source) => {
                let _ = store.close_blocking();
                return Err(CoreError::Runtime(source));
            }
        };
        let bus = EventBus::new(config.event_buffer);
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let settings = PlainSettings::new(store.clone(), bus.clone());
        let diagnostics = Diagnostics::new(
            config.data_dir.join(LOG_DIR),
            settings.clone(),
            Arc::clone(&clock),
        );
        Ok(Core {
            handle: runtime.handle().clone(),
            runtime: Some(runtime),
            store,
            bus,
            settings,
            diagnostics,
            provisioning: Registry::default(),
            audio: AudioSlot::default(),
            clock,
        })
    }

    pub fn subscribe(&self) -> Result<EventSubscription, CoreError> {
        self.bus.subscribe().ok_or(CoreError::Stopped)
    }

    pub fn settings(&self) -> PlainSettings {
        self.settings.clone()
    }

    pub fn diagnostics(&self) -> Diagnostics {
        self.diagnostics.clone()
    }

    pub fn history(&self) -> History {
        History::build(
            self.store.clone(),
            self.bus.clone(),
            Arc::clone(&self.clock),
            HistoryLimits::default(),
        )
    }

    pub fn history_with(&self, limits: HistoryLimits) -> Result<History, HistoryError> {
        History::new(
            self.store.clone(),
            self.bus.clone(),
            Arc::clone(&self.clock),
            limits,
        )
    }

    pub fn start_audio(
        &self,
        backend: Arc<dyn AudioBackend>,
        sink: Arc<dyn AudioRouteSink>,
    ) -> Result<AudioDevices, CoreError> {
        self.audio
            .start(&self.handle, self.bus.clone(), backend, sink)
    }

    pub fn runtime_handle(&self) -> &Handle {
        &self.handle
    }

    pub(crate) fn store(&self) -> &Store {
        &self.store
    }

    pub(crate) fn provisioning(&self) -> &Registry {
        &self.provisioning
    }

    pub(crate) fn bus(&self) -> &EventBus {
        &self.bus
    }

    pub async fn shutdown(mut self) -> Result<(), CoreError> {
        self.bus.close();
        let stored = self.store.close().await;
        if let Some(runtime) = self.runtime.take() {
            stop_runtime(runtime).await;
        }
        stored.map_err(CoreError::from)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.bus.close();
        let _ = self.store.close_blocking();
        if let Some(runtime) = self.runtime.take() {
            if Handle::try_current().is_ok() {
                runtime.shutdown_background();
            } else {
                runtime.shutdown_timeout(RUNTIME_STOP_TIMEOUT);
            }
        }
    }
}

async fn stop_runtime(runtime: Runtime) {
    let slot = Arc::new(Mutex::new(Some(runtime)));
    let worker_slot = Arc::clone(&slot);
    let (done, finished) = oneshot::channel();
    let spawned = thread::Builder::new()
        .name("hail-core-stop".to_owned())
        .spawn(move || {
            let runtime = worker_slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(runtime) = runtime {
                runtime.shutdown_timeout(RUNTIME_STOP_TIMEOUT);
            }
            let _ = done.send(());
        });
    match spawned {
        Ok(_) => {
            let _ = finished.await;
        }
        Err(_) => {
            let runtime = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(runtime) = runtime {
                runtime.shutdown_background();
            }
        }
    }
}
