use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::Manager;
use tauri::test::mock_builder;

use crate::bridge::StopOutcome;
use crate::commands::SharedBridge;
use crate::links::SharedPrefill;
use crate::test_client::{self, MANUAL_PASSWORD, next, recorder};
use crate::test_support::{ScratchDir, invoke, window};
use crate::{context, invoke_handler};

const STOP: Duration = Duration::from_secs(5);
const NEW_PASSWORD: &str = "manual-pass-7707";

fn input(label: &str, password: Option<&str>) -> Value {
    let mut input = json!({
        "label": label, "username": "alice", "domain": "pbx.example",
        "transport": "tls", "srtp": "required"
    });
    if let Some(password) = password {
        input["password"] = json!(password);
    }
    input
}

#[test]
fn the_main_window_manages_manual_accounts_and_audio_devices() {
    let dir = ScratchDir::new("settings");
    let bridge = test_client::bridge(&dir);
    let app = mock_builder()
        .invoke_handler(invoke_handler())
        .build(context())
        .expect("mock app");
    app.manage::<SharedBridge>(Arc::clone(&bridge));
    app.manage::<SharedPrefill>(SharedPrefill::default());
    let main = window(&app, "main");
    let mut shown_as = input("Office", None);
    shown_as["displayName"] = json!("Alice\u{1b}[2J");
    let before_core = [
        (
            "manual_create",
            input("Home\nPBX", Some(MANUAL_PASSWORD)),
            "invalid_argument",
        ),
        (
            "manual_update",
            json!({ "id": "line-1", "input": shown_as }),
            "invalid_argument",
        ),
        (
            "manual_create",
            input("Home PBX", Some(MANUAL_PASSWORD)),
            "unavailable",
        ),
    ];
    for (command, args, code) in before_core {
        assert_eq!(invoke(&main, command, args), Err(json!(code)), "{command}");
    }
    assert!(invoke(&main, "core_start", json!({})).is_ok());

    let created = invoke(
        &main,
        "manual_create",
        input("Home PBX", Some(MANUAL_PASSWORD)),
    )
    .unwrap();
    let id = created["id"].as_str().unwrap().to_owned();
    let answers = [
        (
            "manual_update",
            json!({ "id": id, "input": input("Office", None) }),
        ),
        ("accounts_retry", json!({})),
        (
            "audio_select",
            json!({ "role": "ring", "device": "headset" }),
        ),
        (
            "audio_select",
            json!({ "role": "playback", "device": "default" }),
        ),
    ];
    for (command, args) in answers {
        assert_eq!(invoke(&main, command, args), Ok(Value::Null), "{command}");
    }
    let refusals = [
        (
            "manual_update",
            json!({ "id": id, "input": input("Office", Some("")) }),
            "invalid_argument",
        ),
        (
            "manual_create",
            input("Home PBX", Some("p".repeat(257).as_str())),
            "invalid_argument",
        ),
        (
            "manual_update",
            json!({ "id": "line-1", "input": input("Office", Some(NEW_PASSWORD)) }),
            "not_found",
        ),
        (
            "audio_select",
            json!({ "role": "capture", "device": "speakers" }),
            "not_found",
        ),
        (
            "audio_select",
            json!({ "role": "ring", "device": "" }),
            "invalid_argument",
        ),
        (
            "audio_select",
            json!({ "role": "speaker", "device": "default" }),
            "invalid_argument",
        ),
    ];
    for (command, args, code) in refusals {
        assert_eq!(invoke(&main, command, args), Err(json!(code)), "{command}");
    }

    let (outlet, mut stream) = recorder();
    let state = tauri::async_runtime::block_on(async {
        bridge.subscribe_state(outlet).await.unwrap();
        next(&mut stream).await
    });
    let account = &state["state"]["accounts"][0];
    assert_eq!(account["id"], json!(id));
    assert_eq!(account["label"], "Office");
    assert_eq!(account["kind"], "manual");
    assert_eq!(state["state"]["audio"]["ring"]["choice"], "headset");
    assert_eq!(state["state"]["audio"]["playback"]["choice"], "default");
    assert!(!state.to_string().contains(MANUAL_PASSWORD));

    assert_eq!(
        invoke(&main, "manual_delete", json!({ "id": id })),
        Ok(Value::Null)
    );
    assert_eq!(
        invoke(&main, "manual_delete", json!({ "id": id })),
        Err(json!("not_found"))
    );
    assert_eq!(
        tauri::async_runtime::block_on(bridge.close(STOP)),
        StopOutcome::Clean
    );
}
