use std::path::Path;

use hail_client::wire::{
    DirectoryEntryWire, DirectorySearchWire, HistoryEntryWire, HistoryKindWire, HistoryPageWire,
};
use serde_json::Value;

fn history_page() -> HistoryPageWire {
    HistoryPageWire {
        entries: vec![
            HistoryEntryWire {
                id: "42".to_owned(),
                kind: HistoryKindWire::Missed,
                peer: "sip:201@pbx.example".to_owned(),
                display_name: Some("Ann Lee".to_owned()),
                account_id: "line-1".to_owned(),
                started_at_ms: 1_767_225_600_000,
                duration_ms: 0,
                connected: false,
                reason: "no_answer".to_owned(),
                sip_status: Some(487),
            },
            HistoryEntryWire {
                id: "41".to_owned(),
                kind: HistoryKindWire::Outgoing,
                peer: "tel:+4930201".to_owned(),
                display_name: None,
                account_id: "manual-7".to_owned(),
                started_at_ms: 1_767_222_000_000,
                duration_ms: 95_000,
                connected: true,
                reason: "local_hangup".to_owned(),
                sip_status: None,
            },
        ],
        next_cursor: Some("1767222000000.41".to_owned()),
    }
}

fn directory_results() -> Vec<DirectorySearchWire> {
    vec![
        DirectorySearchWire::Ok {
            entries: vec![
                DirectoryEntryWire {
                    id: "u1".to_owned(),
                    name: "Ann Lee".to_owned(),
                    extensions: vec!["201".to_owned()],
                    email: Some("ann@example.org".to_owned()),
                    department: None,
                    avatar: Some("h0123456789abcdef".to_owned()),
                    source: "https://hail.example.org".to_owned(),
                },
                DirectoryEntryWire {
                    id: "u2".to_owned(),
                    name: "Bo Chen".to_owned(),
                    extensions: Vec::new(),
                    email: None,
                    department: Some("Support".to_owned()),
                    avatar: None,
                    source: "https://hail.example.org".to_owned(),
                },
            ],
            next_cursor: Some("opaque-2".to_owned()),
        },
        DirectorySearchWire::RateLimited {
            retry_after_secs: 7,
        },
        DirectorySearchWire::Unavailable {
            retry_after_secs: None,
        },
        DirectorySearchWire::Superseded,
    ]
}

#[test]
fn history_pages_and_directory_results_match_the_pinned_fixtures() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wire");
    let fixtures = [
        ("history-page.json", serde_json::to_value(history_page())),
        (
            "directory-results.json",
            serde_json::to_value(directory_results()),
        ),
    ];
    for (name, produced) in fixtures {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        let pinned: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            produced.unwrap(),
            pinned,
            "{name} no longer matches the wire format"
        );
    }
}

#[test]
fn debug_output_names_no_number_name_or_cursor() {
    let printed = format!("{:?} {:?}", history_page(), directory_results());
    for private in [
        "201",
        "Ann",
        "4930",
        "ann@",
        "opaque-2",
        "h0123456789abcdef",
    ] {
        assert!(!printed.contains(private), "{private} in {printed}");
    }
}
