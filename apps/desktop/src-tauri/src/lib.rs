mod bridge;
mod commands;
mod error;
mod lifecycle;
mod tray;
mod windows;

use std::sync::Arc;

use tauri::ipc::Invoke;
use tauri::{App, AppHandle, Emitter, Manager, Runtime};

use crate::bridge::{Bridge, CoreEventPayload, EventSink};
use crate::commands::SharedBridge;
use crate::error::report;
use crate::lifecycle::ExitGate;
use crate::tray::TrayState;

pub const CORE_EVENT: &str = "hail://core-event";

struct TauriSink<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> EventSink for TauriSink<R> {
    fn emit(&self, event: CoreEventPayload) {
        if let Err(error) = self.app.emit_to(windows::MAIN, CORE_EVENT, event) {
            report("core event delivery failed", &error);
        }
    }
}

fn manage_state<R: Runtime>(app: &App<R>) {
    let handle = app.handle();
    let data_dir = match handle.path().app_data_dir() {
        Ok(dir) => Some(dir),
        Err(error) => {
            report("app data directory", &error);
            None
        }
    };
    let sink = Arc::new(TauriSink {
        app: handle.clone(),
    });
    app.manage::<SharedBridge>(Arc::new(Bridge::new(data_dir, sink)));
    app.manage(Arc::new(ExitGate::default()));
}

fn setup<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle();
    if let Err(error) = tray::build(handle, TrayState::Unregistered) {
        report("tray icon unavailable", &error);
    }
    windows::create_main(handle)?;
    Ok(())
}

fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

fn invoke_handler<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        commands::core_start,
        commands::core_status,
        commands::tray_set_state,
        commands::window_show_incoming,
        commands::window_hide_incoming,
    ]
}

pub fn run() {
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            windows::show_main(app);
        }))
        .invoke_handler(invoke_handler())
        .on_window_event(lifecycle::on_window_event)
        .setup(setup)
        .build(context());
    match built {
        Ok(app) => {
            manage_state(&app);
            lifecycle::watch_signals(app.handle().clone());
            app.run(lifecycle::on_run_event);
        }
        Err(error) => {
            report("cannot start the app", &error);
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod acl_tests {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{App, Manager, WebviewWindow, WebviewWindowBuilder};

    use super::{context, invoke_handler};
    use crate::bridge::{Bridge, CoreEventPayload, EventSink};
    use crate::commands::SharedBridge;

    const COMMANDS: [&str; 5] = [
        "core_start",
        "core_status",
        "tray_set_state",
        "window_show_incoming",
        "window_hide_incoming",
    ];

    struct NullSink;

    impl EventSink for NullSink {
        fn emit(&self, _event: CoreEventPayload) {}
    }

    fn app() -> App<MockRuntime> {
        let app = mock_builder()
            .invoke_handler(invoke_handler())
            .build(context())
            .expect("mock app");
        app.manage::<SharedBridge>(Arc::new(Bridge::new(None, Arc::new(NullSink))));
        app
    }

    fn window(app: &App<MockRuntime>, label: &str) -> WebviewWindow<MockRuntime> {
        WebviewWindowBuilder::new(app, label, Default::default())
            .build()
            .expect("mock window")
    }

    fn invoke(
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

    fn denied(result: Result<Value, Value>) -> bool {
        matches!(result, Err(Value::String(message)) if message.contains("not allowed"))
    }

    #[test]
    fn the_main_window_reaches_its_commands() {
        let app = app();
        let main = window(&app, "main");

        assert_eq!(
            invoke(&main, "core_status", json!({})),
            Ok(json!({"status": "stopped", "dataDirReady": false}))
        );
        assert_eq!(invoke(&main, "core_start", json!({})), Err(json!("failed")));
        assert_eq!(
            invoke(&main, "tray_set_state", json!({"state": "nonsense"})),
            Err(json!("invalid_argument"))
        );
        assert_eq!(
            invoke(&main, "window_hide_incoming", json!({})),
            Ok(Value::Null)
        );
        for command in [
            "plugin:window|start_dragging",
            "plugin:window|internal_toggle_maximize",
        ] {
            assert!(!denied(invoke(&main, command, json!({}))), "{command}");
        }
        for command in ["plugin:window|close", "plugin:window|set_position"] {
            assert!(denied(invoke(&main, command, json!({}))), "{command}");
        }
    }

    #[test]
    fn the_incoming_window_may_only_dismiss_itself() {
        let app = app();
        let incoming = window(&app, "incoming");

        for command in [
            "core_start",
            "core_status",
            "tray_set_state",
            "window_show_incoming",
        ] {
            assert!(
                denied(invoke(&incoming, command, json!({"state": "offline"}))),
                "{command}"
            );
        }
        assert!(denied(invoke(
            &incoming,
            "plugin:window|start_dragging",
            json!({})
        )));
        assert!(denied(invoke(
            &incoming,
            "plugin:event|listen",
            json!({"event": "hail://core-event", "target": {"kind": "Any"}, "handler": 0})
        )));
        assert_eq!(
            invoke(&incoming, "window_hide_incoming", json!({})),
            Ok(Value::Null)
        );
    }

    #[test]
    fn an_unknown_window_reaches_nothing() {
        let app = app();
        let rogue = window(&app, "rogue");

        for command in COMMANDS {
            assert!(
                denied(invoke(&rogue, command, json!({"state": "offline"}))),
                "{command}"
            );
        }
    }
}
