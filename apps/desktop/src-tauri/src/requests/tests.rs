use serde_json::{Value, json};

use tauri::test::{mock_builder, mock_context, noop_assets};

use hail_core::call_model::MAX_DTMF_DIGITS;

use super::*;
use crate::logging;
use crate::test_client;
use crate::test_support::{ScratchDir, window};

const MARK: &str = "marker-4417";

fn sample(command: &str) -> Value {
    match command {
        "signin_discover" => json!({ "address": "alice@example.org" }),
        "signin_choose_method" => json!({ "methodId": "password" }),
        "signin_answer" => json!({ "stepId": "password", "values": { "password": "pw-77" } }),
        "manual_create" => json!({
            "username": "alice", "domain": "pbx.example", "transport": "tls",
            "srtp": "required", "password": "pw-78"
        }),
        "manual_update" => json!({
            "id": "a1",
            "input": { "username": "alice", "domain": "pbx.example", "transport": "tls", "srtp": "required" }
        }),
        "manual_delete" | "history_delete" => json!({ "id": "a1" }),
        "call_dial" => json!({ "accountId": "a1", "target": "201" }),
        "call_answer"
        | "call_decline"
        | "call_hangup"
        | "call_hold"
        | "call_resume"
        | "call_transfer_complete"
        | "call_consult_cancel" => json!({ "callId": "4" }),
        "call_set_mute" => json!({ "callId": "4", "muted": true }),
        "call_dtmf" => json!({ "callId": "4", "digits": "12#" }),
        "call_transfer_blind" => json!({ "callId": "4", "target": "202" }),
        "call_consult_start" => json!({ "callId": "4", "accountId": "a1", "target": "202" }),
        "call_transfer_request_accept" | "call_transfer_request_reject" => {
            json!({ "transferId": "t1" })
        }
        "call_set_dnd" => json!({ "enabled": true }),
        "audio_select" => json!({ "role": "ring", "device": "default" }),
        "history_page" => json!({ "search": "ali" }),
        "directory_search" => json!({ "text": "ali", "limit": 10 }),
        _ => json!({}),
    }
}

fn route(command: &str) -> &'static Route {
    ROUTES
        .iter()
        .find(|route| route.command == command)
        .unwrap_or_else(|| panic!("no route for {command}"))
}

#[test]
fn every_route_builds_the_request_of_the_same_name() {
    assert_eq!(ROUTES.len(), 34);
    for route in ROUTES {
        let args = sample(route.command);
        assert!(
            parse(route, &args).is_ok(),
            "{} does not build a request",
            route.command
        );
    }
}

#[test]
fn unknown_arguments_and_wrong_shapes_are_refused() {
    for route in ROUTES {
        let mut args = sample(route.command);
        args.as_object_mut()
            .expect("arguments are an object")
            .insert("extra".to_owned(), json!(1));
        assert_eq!(
            parse(route, &args).err(),
            Some(ErrorCode::InvalidArgument),
            "{}",
            route.command
        );
    }
    for args in [json!({ "callId": 4 }), json!({}), json!([]), json!("4")] {
        assert_eq!(
            parse(route("call_hangup"), &args).err(),
            Some(ErrorCode::InvalidArgument),
            "{args}"
        );
    }
}

#[test]
fn sizes_are_checked_before_the_request_is_built() {
    let cases = [
        ("signin_discover", json!({ "address": "a".repeat(513) })),
        ("call_dial", json!({ "accountId": "a1", "target": "201\n" })),
        (
            "call_transfer_blind",
            json!({ "callId": "4", "target": "2".repeat(257) }),
        ),
        ("call_dtmf", json!({ "callId": "4", "digits": "1x" })),
        ("call_hangup", json!({ "callId": "four" })),
        ("manual_delete", json!({ "id": "a".repeat(129) })),
        ("history_page", json!({ "search": "s".repeat(1025) })),
    ];
    for (command, args) in cases {
        assert_eq!(
            parse(route(command), &args).err(),
            Some(ErrorCode::InvalidArgument),
            "{command}"
        );
    }
}

#[test]
fn every_call_route_checks_its_target_digits_and_ids() {
    let refused = |command: &str, key: &str, value: Value| {
        let mut args = sample(command);
        args[key] = value;
        parse(route(command), &args).err() == Some(ErrorCode::InvalidArgument)
    };
    for command in ["call_dial", "call_transfer_blind", "call_consult_start"] {
        assert!(
            refused(command, "target", json!("2".repeat(257))),
            "{command}"
        );
        assert!(refused(command, "target", json!("201\u{7f}")), "{command}");
        assert!(
            !refused(command, "target", json!("2".repeat(256))),
            "{command}"
        );
    }
    for command in ["call_dial", "call_consult_start"] {
        assert!(refused(command, "accountId", json!("a\tb")), "{command}");
    }
    for digits in ["1E", "", &"1".repeat(MAX_DTMF_DIGITS + 1)] {
        assert!(refused("call_dtmf", "digits", json!(digits)), "{digits}");
    }
    assert!(refused("call_set_mute", "muted", json!("yes")));
    assert!(refused("call_set_dnd", "enabled", json!(1)));
    for command in [
        "call_transfer_request_accept",
        "call_transfer_request_reject",
    ] {
        assert!(refused(command, "transferId", json!("")), "{command}");
    }
    for route in ROUTES
        .iter()
        .filter(|route| route.command.starts_with("call_"))
    {
        if sample(route.command).get("callId").is_some() {
            assert!(
                refused(route.command, "callId", json!("4 ")),
                "{}",
                route.command
            );
        }
    }
}

#[test]
fn only_answer_and_decline_are_open_to_the_incoming_window() {
    for route in ROUTES {
        assert!(route.windows.contains(&MAIN), "{}", route.command);
        let incoming = route.windows.contains(&INCOMING);
        assert_eq!(
            incoming,
            matches!(route.command, "call_answer" | "call_decline"),
            "{}",
            route.command
        );
        assert!(route.windows.len() <= 2, "{}", route.command);
    }
}

#[test]
fn the_incoming_window_can_only_answer_or_decline() {
    let dir = ScratchDir::new("answerable");
    let bridge = test_client::bridge(&dir);
    let hangup = parse(route("call_hangup"), &sample("call_hangup")).unwrap();
    let answer = parse(route("call_answer"), &sample("call_answer")).unwrap();
    let decline = parse(route("call_decline"), &sample("call_decline")).unwrap();
    tauri::async_runtime::block_on(async {
        assert_eq!(
            answerable(&bridge, &hangup).await,
            Err(ErrorCode::Forbidden)
        );
        for allowed in [&answer, &decline] {
            assert_eq!(
                answerable(&bridge, allowed).await,
                Err(ErrorCode::Unavailable)
            );
        }
    });
}

#[test]
fn refused_commands_never_log_their_arguments() {
    let dir = ScratchDir::new("quiet-refusals");
    let bridge = test_client::bridge(&dir);
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let main = window(&app, MAIN);
    let rogue = window(&app, "rogue");
    let marked = json!({
        "label": MARK, "username": MARK, "domain": "pbx.example", "transport": "tls",
        "srtp": "required", "password": MARK
    });
    let mut wrong_shape = marked.clone();
    wrong_shape["extra"] = json!(MARK);
    let (answers, logged) = logging::captured(|| {
        tauri::async_runtime::block_on(async {
            let mut answers = Vec::new();
            for (window, args) in [(&rogue, marked), (&main, wrong_shape)] {
                let body = InvokeBody::Json(args);
                answers
                    .push(forward(window.as_ref(), &bridge, route("manual_create"), &body).await);
            }
            answers
        })
    });
    assert_eq!(
        answers,
        [Err(ErrorCode::Forbidden), Err(ErrorCode::InvalidArgument)]
    );
    assert!(logged.contains("window rogue is not allowed"), "{logged}");
    assert!(
        logged.contains("manual_create got arguments of the wrong shape"),
        "{logged}"
    );
    assert!(!logged.contains(MARK), "{logged}");
}
