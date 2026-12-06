use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, Listener, Manager};

use super::*;
use crate::bridge::{Bridge, CoreEventPayload, CoreStatus, EventSink};
use crate::commands::SharedBridge;
use crate::test_support::{invoke, window};
use crate::windows::INCOMING;

#[derive(Default)]
struct Recorder(Mutex<Vec<DialPrefill>>);

impl PrefillSink for Recorder {
    fn announce(&self, prefill: &DialPrefill) {
        self.0.lock().unwrap().push(prefill.clone());
    }
}

#[derive(Default)]
struct CoreEvents(Mutex<Vec<CoreEventPayload>>);

impl EventSink for CoreEvents {
    fn emit(&self, event: CoreEventPayload) {
        self.0.lock().unwrap().push(event);
    }
}

fn number(target: &str) -> DialPrefill {
    DialPrefill {
        kind: PrefillKind::Number,
        target: target.to_owned(),
        display: target.to_owned(),
    }
}

#[test]
fn a_valid_link_is_kept_and_announced() {
    let pending = PendingPrefill::default();
    let sink = Recorder::default();

    let received = receive(["tel:+1-555-0100"], &pending, &sink);

    assert_eq!(received, Some(number("+15550100")));
    assert_eq!(*sink.0.lock().unwrap(), vec![number("+15550100")]);
    assert_eq!(pending.take(), Some(number("+15550100")));
    assert_eq!(pending.take(), None);
}

#[test]
fn a_rejected_link_changes_nothing() {
    let pending = PendingPrefill::default();
    let sink = Recorder::default();
    receive(["tel:+15550100"], &pending, &sink);

    for link in [
        "sip:alice@example.com?Replaces=x",
        "sip:alice:secret@example.com",
        "sip:alice@example.com:0",
        "tel:+1555%0d%0a",
    ] {
        assert_eq!(receive([link], &pending, &sink), None, "{link}");
    }

    assert_eq!(sink.0.lock().unwrap().len(), 1);
    assert_eq!(pending.take(), Some(number("+15550100")));
}

#[test]
fn rapid_links_do_not_pile_up() {
    let pending = PendingPrefill::default();
    let sink = Recorder::default();

    receive(["tel:1001"], &pending, &sink);
    receive(["tel:1002", "sip:bad@", "tel:1003"], &pending, &sink);
    assert_eq!(pending.take(), Some(number("1003")));
    receive(["tel:1004"], &pending, &sink);
    receive(["tel:1005"], &pending, &sink);

    assert_eq!(pending.take(), Some(number("1005")));
    assert_eq!(pending.take(), None);
    assert_eq!(
        *sink.0.lock().unwrap(),
        ["1001", "1003", "1004", "1005"].map(number)
    );
}

#[test]
fn only_dial_links_after_the_program_path_are_read() {
    let argv = [
        "tel:+1999",
        "--flag",
        "/tmp/notes.txt",
        "SIP:alice@example.com",
        "https://example.com",
        "tel:+1555",
    ]
    .map(str::to_owned);

    assert_eq!(
        link_arguments(&argv),
        ["SIP:alice@example.com", "tel:+1555"]
    );
}

fn listen(app: &App<MockRuntime>) -> Arc<Mutex<Vec<Value>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&heard);
    app.listen_any(DIALER_PREFILL_EVENT, move |event| {
        let payload: Value = serde_json::from_str(event.payload()).expect("json payload");
        recorded.lock().unwrap().push(payload);
    });
    heard
}

fn phone() -> Value {
    json!({"kind": "number", "target": "+15550100", "display": "+15550100"})
}

#[test]
fn a_link_into_the_running_app_prefills_and_never_dials() {
    let core_events = Arc::new(CoreEvents::default());
    let bridge: SharedBridge = Arc::new(Bridge::new(None, core_events.clone()));
    let app = mock_builder()
        .invoke_handler(crate::invoke_handler())
        .build(mock_context(noop_assets()))
        .expect("mock app");
    app.manage(Arc::clone(&bridge));
    app.manage(SharedPrefill::default());
    let main = window(&app, MAIN);
    let incoming = window(&app, INCOMING);
    let heard = listen(&app);

    open(app.handle(), ["sip:Alice@Example.com;transport=udp"]);
    crate::lifecycle::on_second_instance(
        app.handle(),
        vec![
            "/Applications/Hail.app/Contents/MacOS/hail".to_owned(),
            "--flag".to_owned(),
            "tel:+1-555-0100".to_owned(),
        ],
        String::new(),
    );

    let alice = json!({
        "kind": "sip",
        "target": "sip:Alice@example.com",
        "display": "Alice@example.com",
    });
    assert_eq!(*heard.lock().unwrap(), vec![alice, phone()]);
    assert_eq!(
        invoke(&incoming, "dialer_take_prefill", json!({})),
        Err(json!("forbidden"))
    );
    assert_eq!(invoke(&main, "dialer_take_prefill", json!({})), Ok(phone()));
    assert_eq!(
        invoke(&main, "dialer_take_prefill", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
    assert!(core_events.0.lock().unwrap().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_link_opened_by_macos_reaches_the_dialer() {
    let app = mock_builder()
        .invoke_handler(crate::invoke_handler())
        .build(mock_context(noop_assets()))
        .expect("mock app");
    app.manage(SharedPrefill::default());
    let main = window(&app, MAIN);
    let heard = listen(&app);
    let urls = ["sip:bad@", "tel:+1-555-0100"]
        .map(|link| tauri::Url::parse(link).expect("url"))
        .to_vec();

    crate::lifecycle::on_run_event(app.handle(), tauri::RunEvent::Opened { urls });

    assert_eq!(*heard.lock().unwrap(), vec![phone()]);
    assert_eq!(invoke(&main, "dialer_take_prefill", json!({})), Ok(phone()));
}
