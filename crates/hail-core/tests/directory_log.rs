mod directory_support;
mod log_support;

use std::time::Duration;

use directory_support::{Lab, Script, person};
use hail_core::directory::DirectoryQuery;
use log_support::Capture;

#[tokio::test]
async fn the_search_text_never_reaches_the_log_or_the_debug_output() {
    let capture = Capture::install();
    let lab = Lab::start(vec![person("u1", "Anna Zebediah", &["101"])]).await;
    lab.server.script(Script::Status {
        status: 429,
        code: "rate_limited",
        retry_after: Some(1),
    });
    let query = DirectoryQuery::new("zebediah");
    let debug = format!("{query:?}");
    let _ = lab.directory.search(query.clone()).await;
    lab.clock.advance(Duration::from_secs(1));
    let page = lab.directory.search(query).await.unwrap();
    let logged = capture.text();
    assert!(logged.contains("directory page"), "{logged}");
    assert_eq!(page.entries.len(), 1);
    assert!(!logged.to_lowercase().contains("zebediah"), "{logged}");
    assert!(!debug.to_lowercase().contains("zebediah"));
    assert!(!format!("{page:?}").contains("Zebediah"));
    assert!(!format!("{:?}", page.entries[0]).contains("u1@example.org"));
}
