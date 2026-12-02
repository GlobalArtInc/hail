use std::sync::mpsc;
use std::time::Duration;

use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{AppHandle, RunEvent};

use crate::bridge::{CoreEventPayload, EventSink};

const MOCK_RUN_LIMIT: Duration = Duration::from_secs(15);

pub struct NullSink;

impl EventSink for NullSink {
    fn emit(&self, _event: CoreEventPayload) {}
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
