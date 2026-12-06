use std::time::Duration;

use crate::events::CoreEvent;
use crate::history::HistoryLimits;
use crate::history::HistoryQuery;
use crate::history::tests::{Lab, all, at, entry, lab, next_event};

fn short() -> HistoryLimits {
    HistoryLimits {
        max_entries: 2,
        max_age: Duration::from_secs(3600),
    }
}

async fn events_after(lab: &Lab, act: impl AsyncFnOnce()) -> Vec<CoreEvent> {
    let mut events = lab.bus.subscribe().unwrap();
    assert_eq!(next_event(&mut events).await, Some(CoreEvent::Started));
    act().await;
    lab.bus.close();
    let mut seen = Vec::new();
    while let Some(event) = next_event(&mut events).await {
        seen.push(event);
    }
    seen
}

#[tokio::test]
async fn an_entry_already_past_the_age_limit_is_not_reported_or_announced() {
    let lab = lab(short());
    let seen = events_after(&lab, async || {
        let late = entry(1, "late", at(&lab, Duration::from_secs(3601)));
        assert!(!lab.history.record(late).await.unwrap());
    })
    .await;
    assert!(seen.is_empty(), "{seen:?}");
    assert!(all(&lab.history).await.is_empty());
}

#[tokio::test]
async fn an_entry_older_than_a_full_history_is_not_reported_or_announced() {
    let lab = lab(short());
    for call in 1..=2u64 {
        let started = at(&lab, Duration::from_secs(100 - call));
        assert!(
            lab.history
                .record(entry(call, "kept", started))
                .await
                .unwrap()
        );
    }
    let seen = events_after(&lab, async || {
        let oldest = entry(3, "oldest", at(&lab, Duration::from_secs(500)));
        assert!(!lab.history.record(oldest).await.unwrap());
    })
    .await;
    assert!(seen.is_empty(), "{seen:?}");
    assert_eq!(all(&lab.history).await.len(), 2);
}

#[tokio::test]
async fn rows_removed_by_the_limits_are_announced_even_when_the_new_entry_is_dropped() {
    let lab = lab(short());
    let started = at(&lab, Duration::from_secs(10));
    assert!(lab.history.record(entry(1, "aged", started)).await.unwrap());
    lab.clock.advance(Duration::from_secs(3600));
    let seen = events_after(&lab, async || {
        let late = entry(2, "late", at(&lab, Duration::from_secs(3601)));
        assert!(!lab.history.record(late).await.unwrap());
    })
    .await;
    assert_eq!(seen, [CoreEvent::HistoryChanged]);
    assert!(all(&lab.history).await.is_empty());
}

#[tokio::test]
async fn a_first_page_that_removes_aged_rows_announces_it_once() {
    let lab = lab(short());
    let started = at(&lab, Duration::from_secs(10));
    assert!(lab.history.record(entry(1, "aged", started)).await.unwrap());
    lab.clock.advance(Duration::from_secs(3600));
    let seen = events_after(&lab, async || {
        assert!(all(&lab.history).await.is_empty());
        assert!(all(&lab.history).await.is_empty());
    })
    .await;
    assert_eq!(seen, [CoreEvent::HistoryChanged]);
}

#[tokio::test]
async fn a_name_with_runs_of_white_space_is_found_by_single_spaces() {
    let lab = lab(HistoryLimits::default());
    let mut named = entry(1, "sip:100@pbx.example", at(&lab, Duration::from_secs(5)));
    named.display_name = Some("Ann  Lee".to_owned());
    assert!(lab.history.record(named).await.unwrap());
    let page = lab
        .history
        .page(HistoryQuery {
            search: Some("ann lee".to_owned()),
            limit: 5,
            after: None,
        })
        .await
        .unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].display_name.as_deref(), Some("Ann  Lee"));
}
