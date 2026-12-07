use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::*;

fn call(id: &str) -> IncomingCallWire {
    IncomingCallWire {
        call_id: id.to_owned(),
        name: None,
        number: "201".to_owned(),
        account_label: "Office".to_owned(),
        waiting: false,
    }
}

#[test]
fn the_panel_follows_the_list_becoming_non_empty_and_empty() {
    let mut ringing = Ringing::default();
    assert_eq!(ringing.update(Vec::new()), None);
    assert_eq!(ringing.update(vec![call("1")]), Some(Change::Show));
    assert_eq!(ringing.update(vec![call("1")]), None);
    assert_eq!(
        ringing.update(vec![call("1"), call("2")]),
        Some(Change::Listed)
    );
    assert_eq!(ringing.ids(), vec!["1".to_owned(), "2".to_owned()]);
    assert_eq!(ringing.update(Vec::new()), Some(Change::Hide));
    assert!(ringing.ids().is_empty());
}

#[test]
fn an_incoming_message_carries_only_the_minimal_call_list() {
    let message = IncomingMessage::Incoming {
        rev: 7,
        calls: vec![IncomingCallWire {
            name: Some("Ana".to_owned()),
            waiting: true,
            ..call("12")
        }],
    };
    assert_eq!(
        serde_json::to_value(&message).unwrap(),
        json!({
            "type": "incoming",
            "rev": 7,
            "calls": [{
                "callId": "12", "name": "Ana", "number": "201",
                "accountLabel": "Office", "waiting": true
            }]
        })
    );
}

#[derive(Default)]
struct Recorded(Mutex<Vec<bool>>);

impl Panel for Recorded {
    fn show(&self) {
        self.0.lock().unwrap().push(true);
    }

    fn hide(&self) {
        self.0.lock().unwrap().push(false);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_panel_driver_applies_each_wanted_state_in_order() {
    let panel = Arc::new(Recorded::default());
    let (wanted, receiver) = watch::channel(false);
    let driver = tokio::spawn(drive_panel(receiver, panel.clone()));
    wanted.send_replace(true);
    tokio::time::timeout(Duration::from_secs(5), async {
        while panel.0.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    wanted.send_replace(false);
    drop(wanted);
    driver.await.unwrap();
    assert_eq!(*panel.0.lock().unwrap(), vec![true, false]);
}
