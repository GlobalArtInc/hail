use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::Manager;
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::SharedBridge;
use crate::bridge::{CoreStatus, StopOutcome};
use crate::export::{Exporter, SharedExporter};
use crate::links::SharedPrefill;
use crate::requests::ROUTES;
use crate::test_client;
use crate::test_support::{ClosedPicker, ScratchDir, invoke, window};
use crate::windows::{INCOMING, MAIN};

const STOP: Duration = Duration::from_secs(5);
const CHANNEL: &str = "__CHANNEL__:7";

fn shell(command: &str) -> Value {
    match command {
        "tray_set_state" => json!({ "state": "offline" }),
        "state_subscribe" | "incoming_subscribe" => json!({ "onMessage": CHANNEL }),
        _ => json!({}),
    }
}

#[test]
fn commands_check_the_window_label_even_without_an_acl() {
    let dir = ScratchDir::new("commands");
    let bridge: SharedBridge = test_client::bridge(&dir);
    let app = mock_builder()
        .invoke_handler(crate::invoke_handler())
        .build(mock_context(noop_assets()))
        .expect("mock app");
    app.manage(Arc::clone(&bridge));
    app.manage::<SharedPrefill>(SharedPrefill::default());
    app.manage::<SharedExporter>(Arc::new(Exporter::new(Arc::new(ClosedPicker))));

    let main_only = [
        "core_start",
        "core_status",
        "state_subscribe",
        "tray_set_state",
        "dialer_take_prefill",
        "diagnostics_export",
    ];
    let incoming = window(&app, INCOMING);
    let rogue = window(&app, "rogue");
    for (label, window) in [(INCOMING, &incoming), ("rogue", &rogue)] {
        for command in main_only {
            assert_eq!(
                invoke(window, command, shell(command)),
                Err(json!("forbidden")),
                "{label} {command}"
            );
        }
        for route in ROUTES {
            let allowed = route.windows.contains(&label);
            let answer = invoke(window, route.command, json!({ "callId": "1" }));
            assert_eq!(
                answer == Err(json!("forbidden")),
                !allowed,
                "{label} {} {answer:?}",
                route.command
            );
        }
    }
    for command in ["incoming_subscribe", "window_hide_incoming"] {
        assert_eq!(
            invoke(&rogue, command, shell(command)),
            Err(json!("forbidden")),
            "{command}"
        );
    }
    let main = window(&app, MAIN);
    assert_eq!(
        invoke(&main, "incoming_subscribe", shell("incoming_subscribe")),
        Err(json!("forbidden"))
    );
    assert_eq!(bridge.status().status, CoreStatus::Stopped);

    assert_eq!(
        invoke(&main, "core_start", json!({})),
        Ok(json!({"status": "running", "dataDirReady": true}))
    );
    assert_eq!(
        invoke(&main, "diagnostics_export", json!({})),
        Err(json!("cancelled"))
    );
    assert_eq!(
        invoke(&main, "call_hangup", json!({ "callId": "1" })),
        Err(json!("unavailable"))
    );
    assert_eq!(
        invoke(&main, "call_hangup", json!({ "callId": "x" })),
        Err(json!("invalid_argument"))
    );
    assert_eq!(
        invoke(&main, "tray_set_state", json!({"state": "offline"})),
        Err(json!("failed"))
    );
    assert_eq!(
        tauri::async_runtime::block_on(bridge.close(STOP)),
        StopOutcome::Clean
    );
}
