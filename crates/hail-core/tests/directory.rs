mod directory_support;

use std::time::Duration;

use directory_support::{Lab, Script, person};
use hail_core::directory::{DirectoryError, DirectoryPage, DirectoryQuery, MAX_QUERY_CHARS};
use tokio::task::JoinHandle;

async fn finished(
    handle: JoinHandle<Result<DirectoryPage, DirectoryError>>,
) -> Result<DirectoryPage, DirectoryError> {
    tokio::time::timeout(Duration::from_secs(20), handle)
        .await
        .expect("the search did not finish")
        .unwrap()
}

fn staff() -> Vec<serde_json::Value> {
    vec![
        person("u1", "Anna Petrova", &["101"]),
        person("u2", "Boris Ivanov", &["102", "1020"]),
        person("u3", "Anton Smirnov", &["103"]),
        person("u4", "Clara Anders", &[]),
    ]
}

fn values(request: &directory_support::Seen, name: &str) -> Option<String> {
    request
        .query
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

#[tokio::test]
async fn a_search_finds_the_entry_and_sends_a_bearer_token_and_the_client_header() {
    let lab = Lab::start(staff()).await;
    let page = lab
        .directory
        .search(DirectoryQuery::new("  boris ").limit(5))
        .await
        .unwrap();
    assert_eq!(page.entries.len(), 1);
    let found = &page.entries[0];
    assert_eq!(found.name, "Boris Ivanov");
    assert_eq!(found.extensions, ["102", "1020"]);
    assert_eq!(found.email.as_deref(), Some("u2@example.org"));
    assert_eq!(found.source, lab.server.fake.issuer);
    assert!(page.next.is_none());
    let requests = lab.server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(values(&requests[0], "q").as_deref(), Some("boris"));
    assert_eq!(values(&requests[0], "limit").as_deref(), Some("5"));
    assert_eq!(values(&requests[0], "cursor"), None);
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some("Bearer access-1")
    );
    assert!(requests[0].hail_client);
}

#[tokio::test]
async fn an_entry_keeps_a_valid_picture_token_and_loses_any_other() {
    let mut people = Vec::new();
    for (id, avatar) in [
        ("u1", Some("h0123456789abcdef")),
        ("u2", None),
        ("u3", Some("h0123456789ABCDEF")),
        ("u4", Some("h0123456789abcdef/../x")),
    ] {
        let mut entry = person(id, &format!("Pictured {id}"), &[]);
        if let Some(token) = avatar {
            entry["avatar"] = serde_json::Value::from(token);
        }
        people.push(entry);
    }
    let lab = Lab::start(people).await;
    let page = lab
        .directory
        .search(DirectoryQuery::new("pictured"))
        .await
        .unwrap();
    let avatars: Vec<_> = page
        .entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.avatar.as_deref()))
        .collect();
    assert_eq!(
        avatars,
        [
            ("u1", Some("h0123456789abcdef")),
            ("u2", None),
            ("u3", None),
            ("u4", None)
        ]
    );
}

#[tokio::test]
async fn pages_follow_the_server_cursor_until_it_ends() {
    let lab = Lab::start(staff()).await;
    let mut names = Vec::new();
    let mut query = DirectoryQuery::new("").limit(3);
    loop {
        let page = lab.directory.search(query.clone()).await.unwrap();
        names.extend(page.entries.into_iter().map(|entry| entry.name));
        match page.next {
            Some(cursor) => query = query.after(cursor),
            None => break,
        }
    }
    assert_eq!(names.len(), 4);
    assert_eq!(lab.server.requests().len(), 2);
    assert_eq!(
        values(&lab.server.requests()[1], "cursor").as_deref(),
        Some("c3")
    );
}

#[tokio::test]
async fn a_busy_server_is_obeyed_without_asking_again_until_its_delay_ends() {
    let lab = Lab::start(staff()).await;
    lab.server.script(Script::Status {
        status: 429,
        code: "rate_limited",
        retry_after: Some(7),
    });
    let first = lab.directory.search(DirectoryQuery::new("an")).await;
    assert_eq!(
        first,
        Err(DirectoryError::RateLimited {
            retry_after: Duration::from_secs(7)
        })
    );
    lab.clock.advance(Duration::from_secs(2));
    let second = lab.directory.search(DirectoryQuery::new("an")).await;
    assert_eq!(
        second,
        Err(DirectoryError::RateLimited {
            retry_after: Duration::from_secs(5)
        })
    );
    assert_eq!(lab.server.requests().len(), 1);
    lab.clock.advance(Duration::from_secs(5));
    let third = lab
        .directory
        .search(DirectoryQuery::new("an"))
        .await
        .unwrap();
    assert_eq!(third.entries.len(), 4);
    assert_eq!(lab.server.requests().len(), 2);
}

#[tokio::test]
async fn a_rate_limit_without_a_delay_uses_the_default_and_a_huge_delay_is_capped() {
    let lab = Lab::start(staff()).await;
    lab.server.script(Script::Status {
        status: 429,
        code: "rate_limited",
        retry_after: None,
    });
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::RateLimited {
            retry_after: hail_core::directory::DEFAULT_RETRY_AFTER
        })
    );
    lab.clock.advance(hail_core::directory::DEFAULT_RETRY_AFTER);
    lab.server.script(Script::Status {
        status: 429,
        code: "rate_limited",
        retry_after: Some(86_400),
    });
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::RateLimited {
            retry_after: hail_core::directory::MAX_RETRY_AFTER
        })
    );
}

#[tokio::test]
async fn an_unavailable_server_reports_the_capped_delay_it_blocks_for() {
    let lab = Lab::start(staff()).await;
    lab.server.script(Script::Status {
        status: 503,
        code: "unavailable",
        retry_after: Some(1_000_000_000_000_000_000),
    });
    let capped = Err(DirectoryError::Unavailable {
        retry_after: Some(hail_core::directory::MAX_RETRY_AFTER),
    });
    assert_eq!(lab.directory.search(DirectoryQuery::new("a")).await, capped);
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::RateLimited {
            retry_after: hail_core::directory::MAX_RETRY_AFTER
        })
    );
    assert_eq!(lab.server.requests().len(), 1);
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_and_the_search_repeated() {
    let lab = Lab::start(staff()).await;
    lab.server
        .fake
        .reject_first
        .store(1, std::sync::atomic::Ordering::SeqCst);
    let page = lab
        .directory
        .search(DirectoryQuery::new("clara"))
        .await
        .unwrap();
    assert_eq!(page.entries.len(), 1);
    let requests = lab.server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some("Bearer access-1")
    );
    assert_eq!(
        requests[1].authorization.as_deref(),
        Some("Bearer access-2")
    );
    assert_eq!(
        lab.server
            .fake
            .tokens
            .load(std::sync::atomic::Ordering::SeqCst),
        2
    );
}

#[tokio::test]
async fn a_second_rejection_after_a_refresh_is_not_retried_again() {
    let lab = Lab::start(staff()).await;
    lab.server
        .fake
        .reject_first
        .store(5, std::sync::atomic::Ordering::SeqCst);
    let outcome = lab.directory.search(DirectoryQuery::new("clara")).await;
    assert_eq!(
        outcome,
        Err(DirectoryError::Unavailable { retry_after: None })
    );
    assert_eq!(lab.server.requests().len(), 2);
}

#[tokio::test]
async fn a_server_that_cannot_be_reached_is_an_error_not_a_panic() {
    let lab = Lab::start(staff()).await;
    let url = lab.server.fake.issuer.clone();
    drop(lab.server);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let outcome = lab.directory.search(DirectoryQuery::new("a")).await;
    assert_eq!(outcome, Err(DirectoryError::Unreachable), "{url}");
}

#[tokio::test]
async fn a_newer_search_cancels_the_running_one_and_replaces_the_waiting_ones() {
    let lab = Lab::start(staff()).await;
    lab.server.script(Script::Hold);
    let running = {
        let directory = lab.directory.clone();
        tokio::spawn(async move { directory.search(DirectoryQuery::new("first")).await })
    };
    directory_support::eventually(|| lab.server.requests().len() == 1).await;
    let second = {
        let directory = lab.directory.clone();
        tokio::spawn(async move { directory.search(DirectoryQuery::new("second")).await })
    };
    let third = {
        let directory = lab.directory.clone();
        tokio::spawn(async move { directory.search(DirectoryQuery::new("third")).await })
    };
    assert_eq!(finished(running).await, Err(DirectoryError::Superseded));
    assert_eq!(finished(second).await, Err(DirectoryError::Superseded));
    assert_eq!(finished(third).await.unwrap().entries.len(), 0);
    let asked: Vec<String> = lab
        .server
        .requests()
        .iter()
        .filter_map(|request| values(request, "q"))
        .collect();
    assert_eq!(asked, ["first", "third"]);
}

#[tokio::test]
async fn invalid_queries_are_refused_before_anything_is_sent() {
    let lab = Lab::start(staff()).await;
    for query in [
        DirectoryQuery::new("x".repeat(MAX_QUERY_CHARS + 1)),
        DirectoryQuery::new("a\u{7}"),
        DirectoryQuery::new("a").limit(51),
        DirectoryQuery::new("a").limit(0),
    ] {
        let outcome = lab.directory.search(query).await;
        assert!(matches!(outcome, Err(DirectoryError::InvalidQuery(_))));
    }
    assert!(lab.server.requests().is_empty());
}

#[tokio::test]
async fn refusals_and_bad_answers_are_told_apart() {
    let lab = Lab::start(staff()).await;
    lab.server.script(Script::Status {
        status: 400,
        code: "invalid_cursor",
        retry_after: None,
    });
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::InvalidCursor)
    );
    lab.server.script(Script::Status {
        status: 400,
        code: "invalid_request",
        retry_after: None,
    });
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::Rejected { status: 400 })
    );
    lab.server.script(Script::Status {
        status: 503,
        code: "unavailable",
        retry_after: Some(3),
    });
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::Unavailable {
            retry_after: Some(Duration::from_secs(3))
        })
    );
    lab.clock.advance(Duration::from_secs(3));
    let crowded = serde_json::json!({
        "entries": [person("a", "A", &[]), person("b", "B", &[])]
    });
    lab.server.script(Script::Body(crowded));
    assert_eq!(
        lab.directory
            .search(DirectoryQuery::new("a").limit(1))
            .await,
        Err(DirectoryError::InvalidResponse)
    );
    lab.server.script(Script::Body(
        serde_json::json!({ "entries": [{ "id": "", "name": "x" }] }),
    ));
    assert_eq!(
        lab.directory.search(DirectoryQuery::new("a")).await,
        Err(DirectoryError::InvalidResponse)
    );
}
