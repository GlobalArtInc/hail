mod common;
mod log_support;

use std::time::{Duration, SystemTime};

use common::TempDir;
use hail_core::history::{HistoryAccount, HistoryKind, HistoryQuery, NewEntry};
use hail_core::{Core, CoreConfig};
use log_support::Capture;

#[tokio::test]
async fn numbers_and_names_never_reach_the_log_or_the_debug_output() {
    let capture = Capture::install();
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let history = core.history();
    let entry = NewEntry {
        call_id: 1,
        account: HistoryAccount::manual("home"),
        kind: HistoryKind::Answered,
        peer: "sip:+49151555000111@pbx.example".to_owned(),
        display_name: Some("Zebediah Quux".to_owned()),
        started: SystemTime::now() - Duration::from_secs(30),
        duration: Duration::from_secs(5),
        connected: true,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    };
    let query = HistoryQuery {
        search: Some("49151555".to_owned()),
        limit: 5,
        after: None,
    };
    let debug = format!("{entry:?} {query:?}");
    assert!(history.record(entry).await.unwrap());
    let page = history.page(query).await.unwrap();
    assert_eq!(page.entries.len(), 1);
    let debug = format!("{debug} {page:?}");
    core.shutdown().await.unwrap();
    let logged = capture.text();
    assert!(logged.contains("call recorded"), "{logged}");
    for needle in ["49151555", "Zebediah", "Quux"] {
        assert!(!logged.contains(needle), "the log leaks {needle}");
        assert!(!debug.contains(needle), "Debug leaks {needle}");
    }
}
