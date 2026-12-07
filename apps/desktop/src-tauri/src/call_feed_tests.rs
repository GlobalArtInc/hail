use std::time::Duration;

use hail_client::engine::EngineSignal;
use hail_core::call_model::{AccountRef, EngineCall, EngineInput};
use serde_json::{Value, json};

use crate::bridge::StopOutcome;
use crate::error::ErrorCode;
use crate::test_client::{Seen, Stream, WAIT, manual_create, request, settle, slow_recorder};
use crate::test_signalled;
use crate::test_support::ScratchDir;

const STOP: Duration = Duration::from_secs(5);
const SLOW_WINDOW: Duration = Duration::from_millis(50);

fn sent_now(stream: &mut Stream, seen: &mut Seen) -> Vec<Value> {
    let mut sent = Vec::new();
    while let Ok(message) = stream.try_recv() {
        seen.apply(&message);
        sent.push(message);
    }
    sent
}

fn calls_slice(sent: &[Value]) -> Option<&Value> {
    sent.iter()
        .rev()
        .find(|message| message["slice"] == "calls")
        .map(|message| &message["value"])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_command_resolves_after_its_calls_slice_was_sent() {
    let dir = ScratchDir::new("call-feed-order");
    let (bridge, signals) = test_signalled::signalled_bridge(&dir);
    bridge.start().await.unwrap();
    let (outlet, mut stream) = slow_recorder(SLOW_WINDOW);
    bridge.subscribe_state(outlet).await.unwrap();
    let mut seen = Seen::default();
    bridge.execute(manual_create()).await.unwrap();
    settle(&mut stream, &mut seen).await;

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
    tokio::time::timeout(WAIT, async {
        while !(bridge.ringing("1").await == Ok(true) && bridge.ringing("2").await == Ok(true)) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the calls did not ring");
    settle(&mut stream, &mut seen).await;

    let before = seen.rev;
    let answer = |id: &str| request(json!({ "cmd": "call_answer", "args": { "callId": id } }));
    bridge.execute(answer("1")).await.unwrap();
    let sent = sent_now(&mut stream, &mut seen);
    assert_eq!(
        sent.first().map(|message| &message["rev"]),
        Some(&json!(before + 1))
    );
    let calls = calls_slice(&sent).expect("no calls slice before the answer resolved");
    assert_eq!(calls[0]["phase"], "answering");

    bridge
        .execute(request(
            json!({ "cmd": "call_decline", "args": { "callId": "2" } }),
        ))
        .await
        .unwrap();
    let sent = sent_now(&mut stream, &mut seen);
    let calls = calls_slice(&sent).expect("no calls slice before the decline resolved");
    let declined = calls
        .as_array()
        .and_then(|calls| calls.iter().find(|call| call["id"] == "2"));
    assert!(
        declined.is_none_or(|call| call["ending"] == true),
        "{calls}"
    );

    bridge
        .execute(request(
            json!({ "cmd": "call_set_dnd", "args": { "enabled": true } }),
        ))
        .await
        .unwrap();
    let sent = sent_now(&mut stream, &mut seen);
    assert!(
        sent.iter()
            .any(|message| message["slice"] == "doNotDisturb" && message["value"] == true),
        "{sent:?}"
    );
    assert_eq!(bridge.execute(answer("9")).await, Err(ErrorCode::NotFound));
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}
