use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::Value;
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{App, AppHandle, RunEvent, WebviewWindow, WebviewWindowBuilder};

use crate::bridge::{CoreEventPayload, EventSink};

const MOCK_RUN_LIMIT: Duration = Duration::from_secs(15);

static SCRATCH: AtomicUsize = AtomicUsize::new(0);

pub struct NullSink;

impl EventSink for NullSink {
    fn emit(&self, _event: CoreEventPayload) {}
}

pub struct ScratchDir(PathBuf);

impl ScratchDir {
    pub fn new(name: &str) -> ScratchDir {
        let unique = SCRATCH.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "hail-desktop-{name}-{}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        ScratchDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct GatedSink {
    pub events: Mutex<Vec<CoreEventPayload>>,
    gate: Mutex<Option<mpsc::Receiver<()>>>,
}

impl GatedSink {
    pub fn new() -> (Arc<GatedSink>, mpsc::Sender<()>) {
        let (open, gate) = mpsc::channel();
        let sink = Arc::new(GatedSink {
            events: Mutex::new(Vec::new()),
            gate: Mutex::new(Some(gate)),
        });
        (sink, open)
    }
}

impl EventSink for GatedSink {
    fn emit(&self, event: CoreEventPayload) {
        self.events.lock().unwrap().push(event);
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
    }
}

pub fn run_mock_app<F>(mut on_event: F) -> Result<(), String>
where
    F: FnMut(&AppHandle<MockRuntime>, &RunEvent) + Send + 'static,
{
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let app = mock_builder()
            .build(mock_context(noop_assets()))
            .expect("mock app");
        app.run_return(move |handle, event| {
            on_event(handle, &event);
            if matches!(event, RunEvent::Exit) {
                let _ = done.send(());
            }
        });
    });
    finished
        .recv_timeout(MOCK_RUN_LIMIT)
        .map_err(|error| format!("the mock app did not exit: {error}"))
}

pub fn window(app: &App<MockRuntime>, label: &str) -> WebviewWindow<MockRuntime> {
    WebviewWindowBuilder::new(app, label, Default::default())
        .build()
        .expect("mock window")
}

pub fn invoke(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    body: Value,
) -> Result<Value, Value> {
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().expect("url"),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        },
    )
    .map(|response| response.deserialize::<Value>().expect("json response"))
}
