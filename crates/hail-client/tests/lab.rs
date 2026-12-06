mod support;

use std::sync::Arc;

use hail_client::wire::{AccountStatusWire, Mirror};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use hail_sip::{AudioConfig, TlsPolicy, TlsTrust};
use serde_json::json;

use support::{Rig, TempDir, request, until};

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "manual: needs the lab Asterisk of scripts/sip-lab-tests.sh up, reachable as HAIL_SIP_LAB_HOST with its CA in HAIL_SIP_LAB_CA"]
async fn a_manual_account_registers_through_the_real_engine() {
    let host = setting("HAIL_SIP_LAB_HOST", "asterisk.lab");
    let dir = TempDir::new();
    let source = dir.path().join("source.wav");
    std::fs::write(&source, b"").unwrap();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.deps.engine = Arc::new(hail_client::engine::start_sip_engine);
    rig.config.engine.tls_trust =
        TlsTrust::CaFiles(vec![setting("HAIL_SIP_LAB_CA", "/certs/ca.pem").into()]);
    rig.config.engine.tls_policy = TlsPolicy::VerifyServer;
    rig.config.engine.audio = AudioConfig::Files {
        source,
        sink: dir.path().join("sink.wav"),
    };
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, |state| {
        state.manual_policy == hail_client::wire::ManualPolicyWire::Allow
    })
    .await;
    let created = client
        .execute(request(json!({
            "cmd": "manual_create",
            "args": {
                "username": "1001", "domain": host, "transport": "tls",
                "srtp": "optional", "password": "test-1001"
            }
        })))
        .await
        .unwrap();
    until(&mut stream, &mut mirror, |state| {
        state
            .accounts
            .first()
            .is_some_and(|account| account.status == AccountStatusWire::Registered)
    })
    .await;
    client
        .execute(request(json!({
            "cmd": "manual_delete",
            "args": { "id": created["id"] }
        })))
        .await
        .unwrap();
    until(&mut stream, &mut mirror, |state| state.accounts.is_empty()).await;
    client.shutdown().await;
}
