use std::sync::Arc;
use std::time::Duration;

use hail_client::engine::EngineSignal;
use hail_core::call_model::{AccountRef, EngineCall, EngineInput};
use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder};
use tauri::{App, Manager};

use crate::bridge::{Bridge, StopOutcome};
use crate::commands::SharedBridge;
use crate::export::{Exporter, SharedExporter};
use crate::links::SharedPrefill;
use crate::requests::ROUTES;
use crate::test_client::{self, RecordingPanel};
use crate::test_signalled;
use crate::test_support::{ClosedPicker, ScratchDir, invoke, window};
use crate::{context, invoke_handler};

const STOP: Duration = Duration::from_secs(5);
const CHANNEL: &str = "__CHANNEL__:7";

const SHELL_COMMANDS: [&str; 8] = [
    "core_start",
    "core_status",
    "state_subscribe",
    "incoming_subscribe",
    "tray_set_state",
    "window_hide_incoming",
    "dialer_take_prefill",
    "diagnostics_export",
];

const FILE_PLUGIN_COMMANDS: [&str; 6] = [
    "plugin:dialog|save",
    "plugin:dialog|open",
    "plugin:dialog|message",
    "plugin:fs|read_file",
    "plugin:fs|write_file",
    "plugin:fs|exists",
];

const INCOMING_COMMANDS: [&str; 4] = [
    "incoming_subscribe",
    "call_answer",
    "call_decline",
    "window_hide_incoming",
];

fn app(bridge: SharedBridge) -> App<MockRuntime> {
    let app = mock_builder()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(invoke_handler())
        .build(context())
        .expect("mock app");
    app.manage::<SharedBridge>(bridge);
    app.manage::<SharedPrefill>(SharedPrefill::default());
    app.manage::<SharedExporter>(Arc::new(Exporter::new(Arc::new(ClosedPicker))));
    app
}

fn idle_app() -> App<MockRuntime> {
    app(Arc::new(Bridge::new(
        None,
        test_client::launcher(),
        Arc::new(RecordingPanel::default()),
    )))
}

fn every_command() -> impl Iterator<Item = &'static str> {
    SHELL_COMMANDS
        .into_iter()
        .chain(ROUTES.iter().map(|route| route.command))
}

fn args(command: &str) -> Value {
    match command {
        "tray_set_state" => json!({ "state": "offline" }),
        "state_subscribe" | "incoming_subscribe" => json!({ "onMessage": CHANNEL }),
        _ => json!({ "callId": "1" }),
    }
}

fn denied(result: Result<Value, Value>) -> bool {
    matches!(result, Err(Value::String(message)) if message.contains("not allowed"))
}

#[test]
fn the_main_window_reaches_its_commands() {
    let app = idle_app();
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
    assert_eq!(
        invoke(&main, "dialer_take_prefill", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(
        invoke(&main, "state_subscribe", args("state_subscribe")),
        Err(json!("unavailable"))
    );
    assert_eq!(
        invoke(&main, "diagnostics_export", json!({})),
        Err(json!("unavailable"))
    );
    assert_eq!(
        invoke(&main, "diagnostics_export", json!({ "path": "/tmp/x.tar" })),
        Err(json!("invalid_argument"))
    );
    for route in ROUTES {
        assert!(
            !denied(invoke(&main, route.command, args(route.command))),
            "{}",
            route.command
        );
    }
    assert!(denied(invoke(
        &main,
        "incoming_subscribe",
        args("incoming_subscribe")
    )));
    for command in [
        "plugin:window|start_dragging",
        "plugin:window|internal_toggle_maximize",
    ] {
        assert!(!denied(invoke(&main, command, json!({}))), "{command}");
    }
    for command in ["plugin:window|close", "plugin:window|set_position"]
        .into_iter()
        .chain(FILE_PLUGIN_COMMANDS)
    {
        assert!(denied(invoke(&main, command, json!({}))), "{command}");
    }
    assert!(denied(invoke(
        &main,
        "diagnostics_set_trace",
        json!({ "enabled": true })
    )));
}

#[test]
fn the_incoming_window_may_only_answer_or_decline_a_ringing_call() {
    let dir = ScratchDir::new("acl-incoming");
    let (bridge, signals) = test_signalled::signalled_bridge(&dir);
    let app = app(Arc::clone(&bridge));
    let main = window(&app, "main");
    let incoming = window(&app, "incoming");
    assert!(invoke(&main, "core_start", json!({})).is_ok());
    let created = invoke(
        &main,
        "manual_create",
        json!({
            "username": "alice", "domain": "pbx.example", "transport": "tls",
            "srtp": "required", "password": "manual-pass-6006"
        }),
    );
    assert!(created.is_ok(), "{created:?}");
    assert!(!format!("{created:?}").contains("manual-pass-6006"));
    let refused = invoke(
        &main,
        "manual_create",
        json!({ "username": "alice", "password": "manual-pass-6006", "port": "x" }),
    );
    assert_eq!(refused, Err(json!("invalid_argument")));

    assert_eq!(
        invoke(&incoming, "incoming_subscribe", args("incoming_subscribe")),
        Ok(Value::Null)
    );
    for engine in [1, 2] {
        signals
            .send(EngineSignal::Call(EngineInput::IncomingCall {
                call: EngineCall::new(engine),
                account: AccountRef::new(1),
                peer: format!("sip:30{engine}@pbx.example"),
                display_name: None,
            }))
            .unwrap();
    }
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(STOP, async {
            while !(bridge.ringing("1").await == Ok(true) && bridge.ringing("2").await == Ok(true))
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the calls did not ring");
    });
    assert_eq!(
        invoke(&incoming, "call_answer", json!({ "callId": "1" })),
        Ok(Value::Null),
        "call_answer on a ringing call reaches the client"
    );
    assert_eq!(
        invoke(&incoming, "call_decline", json!({ "callId": "2" })),
        Ok(Value::Null),
        "call_decline on a ringing call reaches the client"
    );
    for command in ["call_answer", "call_decline"] {
        assert_eq!(
            invoke(&incoming, command, json!({ "callId": "1" })),
            Err(json!("not_found")),
            "{command} on a call that is not ringing"
        );
    }
    assert_eq!(
        invoke(&incoming, "window_hide_incoming", json!({})),
        Ok(Value::Null)
    );
    assert!(denied(invoke(
        &incoming,
        "call_hangup",
        json!({ "callId": "1" })
    )));
    for command in every_command().filter(|command| !INCOMING_COMMANDS.contains(command)) {
        assert!(
            denied(invoke(&incoming, command, args(command))),
            "{command}"
        );
    }
    for command in ["plugin:event|listen", "plugin:window|start_dragging"]
        .into_iter()
        .chain(FILE_PLUGIN_COMMANDS)
    {
        assert!(
            denied(invoke(
                &incoming,
                command,
                json!({"event": "hail://dialer-prefill", "target": {"kind": "Any"}, "handler": 0})
            )),
            "{command}"
        );
    }
    assert_eq!(
        tauri::async_runtime::block_on(bridge.close(STOP)),
        StopOutcome::Clean
    );
}

#[test]
fn an_unknown_window_reaches_nothing() {
    let app = idle_app();
    let rogue = window(&app, "rogue");

    for command in every_command() {
        assert!(denied(invoke(&rogue, command, args(command))), "{command}");
    }
}

#[test]
fn history_and_directory_answer_the_main_window_only() {
    let dir = ScratchDir::new("acl-lookup");
    let bridge = test_client::bridge(&dir);
    let app = app(Arc::clone(&bridge));
    let main = window(&app, "main");
    let incoming = window(&app, "incoming");
    assert!(invoke(&main, "core_start", json!({})).is_ok());

    assert_eq!(
        invoke(&main, "history_page", json!({})),
        Ok(json!({ "entries": [], "nextCursor": null }))
    );
    assert_eq!(
        invoke(&main, "history_mark_seen", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(invoke(&main, "history_clear", json!({})), Ok(Value::Null));
    assert_eq!(
        invoke(&main, "history_delete", json!({ "id": "7" })),
        Err(json!("not_found"))
    );
    assert_eq!(
        invoke(&main, "directory_search", json!({ "text": "ann" })),
        Err(json!("not_signed_in"))
    );
    for (command, args) in [
        ("history_page", json!({ "search": "a".repeat(65) })),
        ("directory_search", json!({ "text": "ann", "limit": 51 })),
    ] {
        assert_eq!(
            invoke(&main, command, args),
            Err(json!("invalid_argument")),
            "{command}"
        );
    }
    for command in [
        "history_page",
        "history_delete",
        "history_clear",
        "history_mark_seen",
        "directory_search",
    ] {
        assert!(
            denied(invoke(
                &incoming,
                command,
                json!({ "id": "7", "text": "a" })
            )),
            "{command}"
        );
    }
    assert_eq!(
        tauri::async_runtime::block_on(bridge.close(STOP)),
        StopOutcome::Clean
    );
}
