mod support;

use std::collections::BTreeMap;
use std::path::Path;

use hail_client::ErrorCode;
use hail_client::wire::{
    CallStatsWire, DiagnosticsWire, ManualPolicyWire, Message, Slice, TraceWire,
};
use hail_core::diagnostics::{CallStats, MediaEncryption, MediaPath, SignallingSecurity};
use serde_json::Value;

use support::sample::{
    accounts, calls, challenge_sign_in, first_run_state, locked_sign_in, sample_state,
    timed_out_sign_in, unanswered_call_failure,
};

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

fn diagnostics() -> DiagnosticsWire {
    let mut reported = CallStats::not_reported();
    reported.codec = Some("opus".to_owned());
    reported.packets_lost = Some(3);
    reported.jitter_ms = Some(4.5);
    reported.estimated_mos = Some(4.25);
    reported.media_path = Some(MediaPath::Relayed);
    reported.signalling = Some(SignallingSecurity::Tls);
    reported.media_encryption = Some(MediaEncryption::SdesSrtp);
    DiagnosticsWire {
        trace: TraceWire {
            on: false,
            expires_at_ms: None,
        },
        stats: BTreeMap::from([
            ("7".to_owned(), CallStatsWire::from(&reported)),
            (
                "8".to_owned(),
                CallStatsWire::from(&CallStats::not_reported()),
            ),
        ]),
    }
}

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
            "slice-sign-in-locked.json",
            json(Message::Slice {
                rev: 15,
                slice: Box::new(Slice::SignIn(locked_sign_in())),
            }),
        ),
        (
            "slice-sign-in-timed-out.json",
            json(Message::Slice {
                rev: 16,
                slice: Box::new(Slice::SignIn(timed_out_sign_in())),
            }),
        ),
        (
            "slice-diagnostics.json",
            json(Message::Slice {
                rev: 15,
                slice: Box::new(Slice::Diagnostics(diagnostics())),
            }),
        ),
        (
            "slice-calls.json",
            json(Message::Slice {
                rev: 15,
                slice: Box::new(Slice::Calls(calls())),
            }),
        ),
        (
            "slice-last-call-failure.json",
            json(Message::Slice {
                rev: 16,
                slice: Box::new(Slice::LastCallFailure(Some(unanswered_call_failure()))),
            }),
        ),
        (
            "slice-user.json",
            json(Message::Slice {
                rev: 18,
                slice: Box::new(Slice::User(sample_state().user)),
            }),
        ),
        (
            "slice-user-cleared.json",
            json(Message::Slice {
                rev: 19,
                slice: Box::new(Slice::User(None)),
            }),
        ),
        (
            "slice-last-call-failure-cleared.json",
            json(Message::Slice {
                rev: 17,
                slice: Box::new(Slice::LastCallFailure(None)),
            }),
        ),
        (
            "slice-manual-policy-view-only.json",
            json(Message::Slice {
                rev: 20,
                slice: Box::new(Slice::ManualPolicy(ManualPolicyWire::ViewOnly)),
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
