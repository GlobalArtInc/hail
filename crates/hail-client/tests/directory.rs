mod support;

use std::io;
use std::sync::{Arc, Mutex, OnceLock};

use hail_client::wire::Mirror;
use hail_client::{Client, ErrorCode};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use serde_json::{Value, json};

use support::directory::{BUSY, DOWN, DirectoryServer, NEXT, SLOW};
use support::server::{remember_issuer, store_with_token};
use support::{Rig, TempDir, WAIT, request, until};

#[derive(Clone)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn captured() -> &'static Captured {
    static LOG: OnceLock<Captured> = OnceLock::new();
    LOG.get_or_init(|| {
        let captured = Captured(Arc::new(Mutex::new(Vec::new())));
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::set_global_default(subscriber).unwrap();
        captured
    })
}

fn search(text: &str) -> hail_client::Request {
    request(json!({ "cmd": "directory_search", "args": { "text": text } }))
}

async fn signed_in(server: &DirectoryServer, dir: &TempDir) -> (Rig, Client) {
    captured();
    remember_issuer(dir.path(), server.issuer()).await;
    let rig = Rig::new(
        dir.path(),
        store_with_token(server.issuer()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| {
        state.session.server.is_some()
    })
    .await;
    (rig, client)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_returns_a_page_and_its_cursor_reaches_the_next_one() {
    let server = DirectoryServer::start().await;
    let dir = TempDir::new();
    let (_rig, client) = signed_in(&server, &dir).await;

    let first = client
        .execute(request(json!({
            "cmd": "directory_search", "args": { "text": "  ann  ", "limit": 2 }
        })))
        .await
        .unwrap();
    assert_eq!(first["status"], "ok");
    assert_eq!(first["nextCursor"], NEXT);
    assert_eq!(first["entries"][0]["name"], "Ann Lee");
    assert_eq!(first["entries"][0]["extensions"], json!(["201"]));
    assert_eq!(first["entries"][0]["source"], server.issuer());
    let second = client
        .execute(request(json!({
            "cmd": "directory_search", "args": { "text": "ann", "cursor": NEXT }
        })))
        .await
        .unwrap();
    assert_eq!(second["entries"][0]["name"], "Cleo Hart");
    assert_eq!(second["nextCursor"], Value::Null);
    let queries = server.fake.queries.lock().unwrap().clone();
    let pair = |key: &str, value: &str| (key.to_owned(), value.to_owned());
    assert!(queries[0].contains(&pair("q", "ann")));
    assert!(queries[0].contains(&pair("limit", "2")));
    assert!(queries[1].contains(&pair("cursor", NEXT)));
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_search_supersedes_the_one_in_flight() {
    let server = DirectoryServer::start().await;
    let dir = TempDir::new();
    let (_rig, client) = signed_in(&server, &dir).await;
    let client = Arc::new(client);

    let arrived = server.fake.slow_arrived.notified();
    let slow = tokio::spawn({
        let client = Arc::clone(&client);
        async move { client.execute(search(SLOW)).await }
    });
    tokio::time::timeout(WAIT, arrived).await.unwrap();
    let newer = tokio::time::timeout(WAIT, client.execute(search("bob")))
        .await
        .expect("the newer search waited for the older one")
        .unwrap();
    assert_eq!(newer["status"], "ok");
    let older = tokio::time::timeout(WAIT, slow).await.unwrap().unwrap();
    assert_eq!(older, Ok(json!({ "status": "superseded" })));
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rate_limited_search_names_the_wait_and_blocks_the_next_one() {
    let server = DirectoryServer::start().await;
    let dir = TempDir::new();
    let (_rig, client) = signed_in(&server, &dir).await;

    let limited = client.execute(search(BUSY)).await;
    assert_eq!(
        limited,
        Ok(json!({ "status": "rate_limited", "retryAfterSecs": 7 }))
    );
    let hits = server.hits();
    let blocked = client.execute(search("ann")).await.unwrap();
    assert_eq!(blocked["status"], "rate_limited");
    assert!(blocked["retryAfterSecs"].as_u64().unwrap() <= 7);
    assert_eq!(server.hits(), hits);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unavailable_server_names_its_wait() {
    let server = DirectoryServer::start().await;
    let dir = TempDir::new();
    let (_rig, client) = signed_in(&server, &dir).await;
    assert_eq!(
        client.execute(search(DOWN)).await,
        Ok(json!({ "status": "unavailable", "retryAfterSecs": 30 }))
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_session_that_is_offline_answers_unavailable() {
    captured();
    let dir = TempDir::new();
    let issuer = {
        let server = DirectoryServer::start().await;
        server.issuer().to_owned()
    };
    remember_issuer(dir.path(), &issuer).await;
    let rig = Rig::new(dir.path(), store_with_token(&issuer), Backend::Memory);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| !state.session.reachable).await;
    assert_eq!(
        client.execute(search("ann")).await,
        Ok(json!({ "status": "unavailable", "retryAfterSecs": null }))
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_session_the_directory_is_not_signed_in() {
    captured();
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    assert_eq!(
        client.execute(search("ann")).await,
        Err(ErrorCode::NotSignedIn)
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn queries_beyond_the_limits_are_refused_before_anything_is_sent() {
    let server = DirectoryServer::start().await;
    let dir = TempDir::new();
    let (_rig, client) = signed_in(&server, &dir).await;
    let hits = server.hits();
    for args in [
        json!({ "text": "a".repeat(65) }),
        json!({ "text": "a\u{7}b" }),
        json!({ "text": "ann", "limit": 51 }),
        json!({ "text": "ann", "limit": 0 }),
        json!({ "text": "ann", "cursor": "" }),
    ] {
        let refused = client
            .execute(request(json!({ "cmd": "directory_search", "args": args })))
            .await;
        assert_eq!(refused, Err(ErrorCode::InvalidArgument), "{args}");
    }
    assert_eq!(
        client
            .execute(request(json!({
                "cmd": "directory_search", "args": { "text": "a".repeat(64), "limit": 50 }
            })))
            .await
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(server.hits(), hits + 1);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn search_text_stays_out_of_the_log() {
    let server = DirectoryServer::start().await;
    let dir = TempDir::new();
    let (_rig, client) = signed_in(&server, &dir).await;
    let marker = "zq-marker-7731";
    client.execute(search(marker)).await.unwrap();
    client
        .execute(request(json!({
            "cmd": "directory_search", "args": { "text": "a\u{7}zq-marker-7731" }
        })))
        .await
        .unwrap_err();
    client
        .execute(request(
            json!({ "cmd": "history_page", "args": { "search": marker } }),
        ))
        .await
        .unwrap();
    client.shutdown().await;
    let log = String::from_utf8(captured().0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("directory page"), "{log}");
    assert!(!log.contains("zq-marker"), "{log}");
}
