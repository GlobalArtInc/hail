use std::net::TcpListener;
use std::time::Duration;

use serde_json::{Map, Value, json};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::*;
use crate::bridge::StopOutcome;
use crate::limits::{MAX_ANSWER_VALUES, MAX_ID_BYTES, MAX_TEXT_BYTES};
use crate::logging;
use crate::test_client::{self, Seen, Stream, recorder, settle, slow_recorder};
use crate::test_support::{ScratchDir, window};

const STOP: Duration = Duration::from_secs(5);
const SLOW_WINDOW: Duration = Duration::from_millis(150);
const MARK: &str = "signin-pass-7731";

fn route(command: &str) -> &'static Route {
    ROUTES
        .iter()
        .find(|route| route.command == command)
        .unwrap_or_else(|| panic!("no route for {command}"))
}

fn values(count: usize, size: usize) -> Value {
    let entries: Map<String, Value> = (0..count)
        .map(|index| (format!("f{index}"), json!("v".repeat(size))))
        .collect();
    json!({ "stepId": "credentials", "values": entries })
}

fn refused(command: &str, args: &Value) -> bool {
    parse(route(command), args).err() == Some(ErrorCode::InvalidArgument)
}

fn closed_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    listener.local_addr().expect("a bound address").port()
}

fn drained(stream: &mut Stream, seen: &mut Seen) -> Vec<Value> {
    let mut sign_in = Vec::new();
    while let Ok(message) = stream.try_recv() {
        seen.apply(&message);
        if message["slice"] == "signIn" || message["type"] == "snapshot" {
            sign_in.push(seen.state["signIn"].clone());
        }
    }
    sign_in
}

#[test]
fn a_sign_in_answer_is_bounded_before_the_request_is_built() {
    let answer = route("signin_answer");
    assert!(parse(answer, &values(MAX_ANSWER_VALUES, MAX_TEXT_BYTES)).is_ok());
    assert!(refused("signin_answer", &values(MAX_ANSWER_VALUES + 1, 1)));
    assert!(refused("signin_answer", &values(1, MAX_TEXT_BYTES + 1)));
    for step_id in [
        String::new(),
        "s".repeat(MAX_ID_BYTES + 1),
        "s\n1".to_owned(),
    ] {
        let args = json!({ "stepId": step_id, "values": {} });
        assert!(refused("signin_answer", &args), "{step_id:?}");
    }
    for value in [
        json!(7),
        json!(["a"]),
        json!({ "nested": "a" }),
        json!(null),
    ] {
        let args = json!({ "stepId": "credentials", "values": { "password": value } });
        assert!(refused("signin_answer", &args), "{args}");
    }
    assert!(refused(
        "signin_choose_method",
        &json!({ "methodId": "sso\u{7}" })
    ));
}

#[test]
fn no_sign_in_command_takes_a_url_or_a_path() {
    let commands = [
        ("signin_discover", json!({ "address": "alice@example.org" })),
        ("signin_choose_method", json!({ "methodId": "sso" })),
        ("signin_answer", json!({ "stepId": "s", "values": {} })),
        ("signin_back", json!({})),
        ("session_sign_out", json!({})),
    ];
    for (command, args) in commands {
        assert!(parse(route(command), &args).is_ok(), "{command}");
        for key in ["url", "redirectUri", "path", "authorizeUrl"] {
            let mut extended = args.clone();
            extended[key] = json!("https://evil.example/authorize");
            assert!(refused(command, &extended), "{command} took {key}");
        }
    }
}

#[test]
fn a_sign_in_password_stays_out_of_debug_text_and_the_bridge_log() {
    let parsed = parse(
        route("signin_answer"),
        &json!({ "stepId": "credentials", "values": { "password": MARK } }),
    )
    .expect("an answer parses");
    let printed = format!("{parsed:?} {parsed:#?}");
    assert!(!printed.contains(MARK), "{printed}");
    assert!(printed.contains("[redacted]"), "{printed}");

    let dir = ScratchDir::new("signin-quiet");
    let bridge = test_client::bridge(&dir);
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let main = window(&app, MAIN);
    let incoming = window(&app, INCOMING);
    let long = format!("{MARK}{}", "x".repeat(MAX_TEXT_BYTES));
    let (answers, logged) = logging::captured(|| {
        tauri::async_runtime::block_on(async {
            let mut answers = Vec::new();
            for (window, args) in [
                (
                    &incoming,
                    json!({ "stepId": "s", "values": { "password": MARK } }),
                ),
                (
                    &main,
                    json!({ "stepId": "s", "values": { "password": long } }),
                ),
                (
                    &main,
                    json!({ "stepId": "s", "values": { "password": MARK }, "extra": MARK }),
                ),
            ] {
                let body = InvokeBody::Json(args);
                answers
                    .push(forward(window.as_ref(), &bridge, route("signin_answer"), &body).await);
            }
            answers
        })
    });
    assert_eq!(
        answers,
        [
            Err(ErrorCode::Forbidden),
            Err(ErrorCode::InvalidArgument),
            Err(ErrorCode::InvalidArgument)
        ]
    );
    assert!(
        logged.contains("signin_answer got arguments of the wrong shape"),
        "{logged}"
    );
    assert!(!logged.contains(MARK), "{logged}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_answer_never_shows_its_password_to_the_window() {
    let dir = ScratchDir::new("signin-window");
    let bridge = test_client::bridge(&dir);
    bridge.start().await.expect("the bridge starts");
    let (outlet, mut stream) = recorder();
    bridge.subscribe_state(outlet).await.unwrap();
    let request = parse(
        route("signin_answer"),
        &json!({ "stepId": "credentials", "values": { "password": MARK } }),
    )
    .unwrap();
    assert_eq!(bridge.execute(request).await, Err(ErrorCode::Refused));
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
    let mut seen = 0;
    while let Some(message) = stream.recv().await {
        seen += 1;
        assert!(!message.to_string().contains(MARK), "{message}");
    }
    assert!(seen >= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_request_resolves_after_the_state_it_produced_was_sent() {
    let dir = ScratchDir::new("signin-order");
    let bridge = test_client::bridge(&dir);
    bridge.start().await.expect("the bridge starts");
    let (outlet, mut stream) = slow_recorder(SLOW_WINDOW);
    bridge.subscribe_state(outlet).await.unwrap();
    let mut seen = Seen::default();
    settle(&mut stream, &mut seen).await;

    let skip = parse(route("signin_skip"), &json!({})).unwrap();
    assert_eq!(bridge.execute(skip).await, Ok(Value::Null));
    let sent = stream
        .try_recv()
        .expect("signin_skip resolved before its state was sent");
    assert_eq!(sent["rev"], seen.rev + 1);
    seen.apply(&sent);
    assert_eq!(seen.state["session"]["kind"], "personal_only");

    let address = format!("https://127.0.0.1:{}", closed_port());
    let discover = parse(route("signin_discover"), &json!({ "address": address })).unwrap();
    assert_eq!(bridge.execute(discover).await, Ok(Value::Null));
    let steps = drained(&mut stream, &mut seen);
    let first = steps.first().expect("the resolving step was sent");
    assert_eq!(first["step"], "resolving");
    assert_eq!(first["domain"], "127.0.0.1");
    assert_eq!(first["busy"], true);
    let last = steps.last().expect("the failed step was sent");
    assert_eq!(last["step"], "failed");
    assert_eq!(last["failure"], "offline");
    assert_eq!(last["domain"], "127.0.0.1");
    assert_eq!(last["busy"], false);
    assert!(last.get("retryAfterSecs").is_none(), "{last}");

    let stale = parse(
        route("signin_answer"),
        &json!({ "stepId": "credentials", "values": { "password": MARK } }),
    )
    .unwrap();
    assert_eq!(bridge.execute(stale).await, Err(ErrorCode::Refused));
    assert!(drained(&mut stream, &mut seen).is_empty());
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}
