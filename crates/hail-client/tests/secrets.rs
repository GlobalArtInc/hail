mod support;

use std::io;
use std::sync::{Arc, Mutex};

use hail_client::wire::{AccountStatusWire, Mirror};
use hail_client::{Client, Subscription};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use serde_json::json;

use support::server::{Discovery, REFRESH_TOKEN, remember_issuer, store_with_token};
use support::{Rig, TempDir, manual_create, request, until};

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

const CREATED: &str = "manual-pass-5590";
const UPDATED: &str = "manual-pass-6601";

#[tokio::test(flavor = "multi_thread")]
async fn passwords_and_tokens_stay_out_of_the_stream_debug_output_and_logs() {
    let captured = Captured(Arc::new(Mutex::new(Vec::new())));
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let mut seen = Vec::new();
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let created = client.execute(manual_create(CREATED)).await.unwrap();
    let id = created["id"].as_str().unwrap().to_owned();
    let update = request(json!({
        "cmd": "manual_update",
        "args": { "id": id, "input": {
            "username": "alice", "domain": "pbx.example", "transport": "udp",
            "srtp": "off", "password": UPDATED
        } }
    }));
    seen.push(format!("{update:?}"));
    client.execute(update).await.unwrap();
    let refused = client.execute(manual_create("short\u{7}")).await;
    seen.push(format!("{refused:?}"));
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| {
        state
            .accounts
            .first()
            .is_some_and(|account| account.status == AccountStatusWire::Registered)
    })
    .await;
    seen.extend(drain(&client, stream, mirror).await);
    let configs = rig.port.configs.lock().unwrap().clone();
    assert!(configs.len() >= 2, "{configs:?}");
    seen.extend(configs);

    let server = Discovery::start(None).await;
    let dir = TempDir::new();
    remember_issuer(dir.path(), &server.issuer).await;
    let rig = Rig::new(
        dir.path(),
        store_with_token(&server.issuer),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| {
        state.session.server.is_some()
    })
    .await;
    seen.extend(drain(&client, stream, mirror).await);
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(!log.is_empty());
    seen.push(log);

    for text in seen {
        for secret in [CREATED, UPDATED, REFRESH_TOKEN, "short\u{7}"] {
            assert!(!text.contains(secret), "{secret} leaked into {text}");
        }
    }
}

async fn drain(client: &Client, mut stream: Subscription, mut mirror: Mirror) -> Vec<String> {
    client.shutdown().await;
    while let Some(message) = stream.recv().await {
        mirror.apply(message);
    }
    let state = mirror.state().unwrap();
    vec![serde_json::to_string(state).unwrap(), format!("{state:?}")]
}
