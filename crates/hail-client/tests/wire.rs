mod support;

use std::path::Path;

use hail_client::ErrorCode;
use hail_client::wire::{Message, Slice};
use serde_json::Value;

use support::sample::{accounts, calls, challenge_sign_in, first_run_state, sample_state};

const CODES: [ErrorCode; 11] = [
    ErrorCode::Failed,
    ErrorCode::Stopping,
    ErrorCode::InvalidArgument,
    ErrorCode::Forbidden,
    ErrorCode::Busy,
    ErrorCode::NotFound,
    ErrorCode::Refused,
    ErrorCode::NotSignedIn,
    ErrorCode::Unavailable,
    ErrorCode::AlreadyExists,
    ErrorCode::Cancelled,
];

fn fixtures() -> Vec<(&'static str, Value)> {
    let json = |message: Message| serde_json::to_value(message).unwrap();
    vec![
        (
            "snapshot-first-run.json",
            json(Message::Snapshot {
                rev: 1,
                state: Box::new(first_run_state()),
            }),
        ),
        (
            "snapshot-signed-in.json",
            json(Message::Snapshot {
                rev: 12,
                state: Box::new(sample_state()),
            }),
        ),
        (
            "slice-accounts.json",
            json(Message::Slice {
                rev: 13,
                slice: Box::new(Slice::Accounts(accounts())),
            }),
        ),
        (
            "slice-sign-in.json",
            json(Message::Slice {
                rev: 14,
                slice: Box::new(Slice::SignIn(challenge_sign_in())),
            }),
        ),
        (
            "slice-calls.json",
            json(Message::Slice {
                rev: 15,
                slice: Box::new(Slice::Calls(calls())),
            }),
        ),
        ("error-codes.json", serde_json::to_value(CODES).unwrap()),
    ]
}

#[test]
fn the_wire_format_matches_the_pinned_fixtures() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wire");
    for (name, produced) in fixtures() {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        let pinned: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(produced, pinned, "{name} no longer matches the wire format");
    }
}
