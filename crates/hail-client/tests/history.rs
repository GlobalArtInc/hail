mod support;

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hail_client::wire::{Applied, Message, Mirror, WireState};
use hail_client::{Client, ErrorCode, HISTORY_SEEN_SETTING, Subscription};
use hail_core::auth::MemorySecretStore;
use hail_core::history::{HistoryAccount, HistoryKind, NewEntry};
use hail_core::secrets::Backend;
use hail_core::{Core, CoreConfig};
use serde_json::{Value, json};

use support::{Rig, TempDir, request, until};

const PAGE: usize = 200;

struct Seed {
    call_id: u64,
    peer: &'static str,
    name: Option<&'static str>,
    kind: HistoryKind,
    minutes_ago: u64,
}

fn seed(call_id: u64, peer: &'static str, name: Option<&'static str>, kind: HistoryKind) -> Seed {
    Seed {
        call_id,
        peer,
        name,
        kind,
        minutes_ago: call_id,
    }
}

async fn with_core<T>(dir: &Path, work: impl AsyncFnOnce(&Core) -> T) -> T {
    let config = CoreConfig::new(dir);
    let core = tokio::task::spawn_blocking(move || Core::start(config))
        .await
        .unwrap()
        .unwrap();
    let result = work(&core).await;
    core.shutdown().await.unwrap();
    result
}

async fn record(dir: &Path, seeds: Vec<Seed>) {
    let now = SystemTime::now();
    with_core(dir, async |core| {
        let history = core.history();
        for seed in seeds {
            let kept = history
                .record(NewEntry {
                    call_id: seed.call_id,
                    account: HistoryAccount::manual("home"),
                    kind: seed.kind,
                    peer: seed.peer.to_owned(),
                    display_name: seed.name.map(str::to_owned),
                    started: now - Duration::from_secs(seed.minutes_ago * 60),
                    duration: Duration::from_secs(5),
                    connected: seed.kind != HistoryKind::Missed,
                    reason: "remote_hangup".to_owned(),
                    sip_status: None,
                })
                .await
                .unwrap();
            assert!(kept);
        }
    })
    .await;
}

async fn started(dir: &Path) -> (Client, Subscription, Mirror, WireState) {
    let rig = Rig::new(dir, Arc::new(MemorySecretStore::new()), Backend::Memory);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    let state = until(&mut stream, &mut mirror, |_| true).await;
    (client, stream, mirror, state)
}

async fn page(client: &Client, args: Value) -> Result<Value, ErrorCode> {
    client
        .execute(request(json!({ "cmd": "history_page", "args": args })))
        .await
}

fn ready(stream: &mut Subscription, mirror: &mut Mirror) -> Vec<Message> {
    let mut seen = Vec::new();
    while let Ok(Some(message)) = stream.recv().now_or_ready() {
        assert_eq!(mirror.apply(message.clone()), Applied::Updated);
        seen.push(message);
    }
    seen
}

trait NowOrReady: Future + Sized {
    fn now_or_ready(self) -> Result<Self::Output, ()>;
}

impl<F: Future> NowOrReady for F {
    fn now_or_ready(self) -> Result<F::Output, ()> {
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);
        let mut future = std::pin::pin!(self);
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(output) => Ok(output),
            std::task::Poll::Pending => Err(()),
        }
    }
}

fn ids(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_follow_the_cursor_newest_first_without_gaps_or_repeats() {
    let dir = TempDir::new();
    let total = 2 * PAGE + 3;
    let seeds = (1..=total as u64)
        .map(|id| Seed {
            minutes_ago: id / 3,
            ..seed(id, "sip:200@pbx.example", None, HistoryKind::Answered)
        })
        .collect();
    record(dir.path(), seeds).await;
    let (client, _stream, _mirror, _) = started(dir.path()).await;

    let mut seen = Vec::new();
    let mut starts = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let args = if cursor.is_null() {
            json!({})
        } else {
            json!({ "cursor": cursor })
        };
        let page = page(&client, args).await.unwrap();
        assert!(page["entries"].as_array().unwrap().len() <= PAGE);
        seen.extend(ids(&page));
        starts.extend(
            page["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["startedAtMs"].as_u64().unwrap()),
        );
        cursor = page["nextCursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(seen.len(), total);
    assert_eq!(seen.iter().collect::<HashSet<_>>().len(), total);
    assert!(starts.windows(2).all(|pair| pair[0] >= pair[1]));
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_carries_the_facts_of_each_call_and_search_matches_number_or_name() {
    let dir = TempDir::new();
    record(
        dir.path(),
        vec![
            seed(
                1,
                "sip:201@pbx.example",
                Some("Ann  Lee"),
                HistoryKind::Missed,
            ),
            seed(
                2,
                "sip:302@pbx.example",
                Some("Bob Stone"),
                HistoryKind::Outgoing,
            ),
            seed(3, "tel:+4930201", None, HistoryKind::Rejected),
        ],
    )
    .await;
    let (client, _stream, _mirror, _) = started(dir.path()).await;

    let all = page(&client, json!({})).await.unwrap();
    assert_eq!(all["nextCursor"], Value::Null);
    let first = &all["entries"][0];
    assert_eq!(first["kind"], "missed");
    assert_eq!(first["peer"], "sip:201@pbx.example");
    assert_eq!(first["displayName"], "Ann  Lee");
    assert_eq!(first["accountId"], "home");
    assert_eq!(first["connected"], false);
    assert_eq!(first["reason"], "remote_hangup");
    assert_eq!(first["sipStatus"], Value::Null);
    let names = |page: &Value| -> Vec<Value> {
        page["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["peer"].clone())
            .collect()
    };
    let by_name = page(&client, json!({ "search": "ANN LEE" })).await.unwrap();
    assert_eq!(names(&by_name), vec![json!("sip:201@pbx.example")]);
    let by_number = page(&client, json!({ "search": "0201" })).await.unwrap();
    assert_eq!(names(&by_number), vec![json!("tel:+4930201")]);
    let shared = page(&client, json!({ "search": "@pbx" })).await.unwrap();
    assert_eq!(shared["entries"].as_array().unwrap().len(), 2);

    for args in [
        json!({ "search": "x".repeat(65) }),
        json!({ "search": "a\u{7}" }),
        json!({ "cursor": "not-a-cursor" }),
    ] {
        assert_eq!(
            page(&client, args.clone()).await,
            Err(ErrorCode::InvalidArgument),
            "{args}"
        );
    }
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_and_clear_remove_entries_and_publish_the_change_before_they_resolve() {
    let dir = TempDir::new();
    record(
        dir.path(),
        vec![
            seed(1, "sip:201@pbx.example", None, HistoryKind::Answered),
            seed(2, "sip:202@pbx.example", None, HistoryKind::Answered),
            seed(3, "sip:203@pbx.example", None, HistoryKind::Answered),
        ],
    )
    .await;
    let (client, mut stream, mut mirror, state) = started(dir.path()).await;
    let rev = state.history.rev;

    let before = ids(&page(&client, json!({})).await.unwrap());
    let gone = before[1].clone();
    let delete = |id: &str| request(json!({ "cmd": "history_delete", "args": { "id": id } }));
    assert_eq!(client.execute(delete(&gone)).await, Ok(Value::Null));
    ready(&mut stream, &mut mirror);
    let after_delete = mirror.state().unwrap().history.rev;
    assert!(after_delete > rev);
    let left = ids(&page(&client, json!({})).await.unwrap());
    assert_eq!(left, vec![before[0].clone(), before[2].clone()]);

    assert_eq!(
        client.execute(delete(&gone)).await,
        Err(ErrorCode::NotFound)
    );
    for bad in ["abc", "-1", "+1", "99999999999999999999"] {
        assert_eq!(
            client.execute(delete(bad)).await,
            Err(ErrorCode::InvalidArgument),
            "{bad}"
        );
    }

    let clear = request(json!({ "cmd": "history_clear" }));
    assert_eq!(client.execute(clear).await, Ok(Value::Null));
    ready(&mut stream, &mut mirror);
    assert!(mirror.state().unwrap().history.rev > after_delete);
    assert_eq!(
        page(&client, json!({})).await.unwrap()["entries"],
        json!([])
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_seen_mark_is_published_and_survives_a_restart() {
    let dir = TempDir::new();
    let (client, mut stream, mut mirror, state) = started(dir.path()).await;
    assert_eq!(state.history.seen_until_ms, 0);
    let millis = || {
        u64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap()
    };

    let before = millis();
    let mark = request(json!({ "cmd": "history_mark_seen" }));
    assert_eq!(client.execute(mark).await, Ok(Value::Null));
    let after = millis();
    ready(&mut stream, &mut mirror);
    let seen = mirror.state().unwrap().history.seen_until_ms;
    assert!((before..=after).contains(&seen), "{seen}");
    client.shutdown().await;
    drop(stream);

    let stored = with_core(dir.path(), async |core| {
        core.settings().get_int(HISTORY_SEEN_SETTING).await.unwrap()
    })
    .await;
    assert_eq!(stored, Some(i64::try_from(seen).unwrap()));
    let (client, _stream, _mirror, state) = started(dir.path()).await;
    assert_eq!(state.history.seen_until_ms, seen);
    client.shutdown().await;
}
