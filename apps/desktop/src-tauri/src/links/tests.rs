use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::{Listener, Manager};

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
    receive(["tel:1004"], &pending, &sink);

    assert_eq!(pending.take(), Some(number("1004")));
    assert_eq!(pending.take(), None);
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
    let heard = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&heard);
    app.listen_any(DIALER_PREFILL_EVENT, move |event| {
        let payload: Value = serde_json::from_str(event.payload()).expect("json payload");
        recorded.lock().unwrap().push(payload);
    });

    open(app.handle(), ["sip:Alice@Example.com;transport=tcp"]);
    open_arguments(
        app.handle(),
        &[
            "tel:+1999".to_owned(),
            "--flag".to_owned(),
            "tel:+1-555-0100".to_owned(),
        ],
    );

    let alice = json!({
        "kind": "sip",
        "target": "sip:Alice@example.com;transport=tcp",
        "display": "Alice@example.com",
    });
    let phone = json!({"kind": "number", "target": "+15550100", "display": "+15550100"});
    assert_eq!(*heard.lock().unwrap(), vec![alice, phone.clone()]);
    assert_eq!(
        invoke(&incoming, "dialer_take_prefill", json!({})),
        Err(json!("forbidden"))
    );
    assert_eq!(invoke(&main, "dialer_take_prefill", json!({})), Ok(phone));
    assert_eq!(
        invoke(&main, "dialer_take_prefill", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
    assert!(core_events.0.lock().unwrap().is_empty());
}
