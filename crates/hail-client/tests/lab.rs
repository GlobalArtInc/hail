mod support;

use std::sync::Arc;

use hail_client::wire::{AccountStatusWire, CallMediaWire, CallPhaseWire, Mirror};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use hail_sip::{AudioConfig, TlsPolicy, TlsTrust};
use serde_json::json;

use support::{Rig, TempDir, request, until};

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn lab_rig(dir: &TempDir) -> Rig {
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
    rig
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "manual: needs the lab Asterisk of scripts/sip-lab-tests.sh up, reachable as HAIL_SIP_LAB_HOST with its CA in HAIL_SIP_LAB_CA"]
async fn a_manual_account_registers_through_the_real_engine() {
    let host = setting("HAIL_SIP_LAB_HOST", "asterisk.lab");
    let dir = TempDir::new();
    let rig = lab_rig(&dir);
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

#[tokio::test(flavor = "multi_thread")]
#[ignore = "manual: needs the lab Asterisk of scripts/sip-lab-tests.sh up, reachable as HAIL_SIP_LAB_HOST with its CA in HAIL_SIP_LAB_CA"]
async fn an_echo_call_is_held_resumed_muted_and_hung_up_through_the_real_engine() {
    let host = setting("HAIL_SIP_LAB_HOST", "asterisk.lab");
    let dir = TempDir::new();
    let client = lab_rig(&dir).start().await;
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
    let run = |cmd: &str, args: serde_json::Value| {
        client.execute(request(json!({ "cmd": cmd, "args": args })))
    };
    let placed = run(
        "call_dial",
        json!({ "accountId": created["id"], "target": "9196" }),
    )
    .await
    .unwrap();
    let id = placed["callId"].clone();
    let media = |wanted: CallMediaWire| {
        move |state: &hail_client::wire::WireState| {
            state.calls.first().is_some_and(|call| {
                call.phase == CallPhaseWire::Established && call.media == wanted
            })
        }
    };
    until(&mut stream, &mut mirror, media(CallMediaWire::Live)).await;
    run("call_dtmf", json!({ "callId": id, "digits": "123#" }))
        .await
        .unwrap();
    run("call_hold", json!({ "callId": id })).await.unwrap();
    until(&mut stream, &mut mirror, media(CallMediaWire::Held)).await;
    run("call_resume", json!({ "callId": id })).await.unwrap();
    until(&mut stream, &mut mirror, media(CallMediaWire::Live)).await;
    run("call_set_mute", json!({ "callId": id, "muted": true }))
        .await
        .unwrap();
    until(&mut stream, &mut mirror, |state| {
        state.calls.first().is_some_and(|call| call.muted)
    })
    .await;
    run("call_hangup", json!({ "callId": id })).await.unwrap();
    until(&mut stream, &mut mirror, |state| state.calls.is_empty()).await;
    client.shutdown().await;
}
