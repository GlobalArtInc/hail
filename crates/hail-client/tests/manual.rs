mod support;

use std::sync::Arc;
use std::time::Duration;

use hail_client::wire::{AccountKind, AccountStatusWire, ManualPolicyWire, Mirror, WireState};
use hail_client::{Client, ErrorCode, Subscription};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretStore};
use hail_core::secrets::Backend;
use hail_proto::discovery::Issuer;
use hail_proto::profile::{Srtp, Transport};
use serde_json::{Value, json};

use support::server::{
    Discovery, LINE_AOR, LINE_ID, LINE_PASSWORD, remember_issuer, store_with_token,
};
use support::signin::{SigninServer, bare, code_reply, credentials_step, sign_in};
use support::{Rig, TempDir, WAIT, manual_create, request, settled, until};

const FIRST: &str = "manual-pass-1201";
const SECOND: &str = "manual-pass-1202";
const MANUAL_AOR: &str = "sip:alice@pbx.example";

fn update(id: &str, password: Option<&str>) -> hail_client::Request {
    let mut input = json!({
        "label": "Office", "username": "alice", "domain": "pbx.example",
        "transport": "udp", "srtp": "off"
    });
    if let Some(password) = password {
        input["password"] = json!(password);
    }
    request(json!({ "cmd": "manual_update", "args": { "id": id, "input": input } }))
}

fn delete(id: &str) -> hail_client::Request {
    request(json!({ "cmd": "manual_delete", "args": { "id": id } }))
}

fn stored(store: &MemorySecretStore, id: &str) -> Option<String> {
    store
        .load(&SecretKey::manual_password(id))
        .unwrap()
        .map(|secret| secret.expose().to_owned())
}

fn manual(state: &WireState) -> Option<&hail_client::wire::AccountWire> {
    state
        .accounts
        .iter()
        .find(|account| account.kind == AccountKind::Manual)
}

fn registered_manual(state: &WireState) -> bool {
    manual(state).is_some_and(|account| account.status == AccountStatusWire::Registered)
}

async fn engine_has(rig: &Rig, aor: &str, expected: bool) {
    tokio::time::timeout(WAIT, async {
        loop {
            let present = rig
                .port
                .registered
                .lock()
                .unwrap()
                .iter()
                .any(|(_, registered)| registered == aor);
            if present == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{aor} registered should be {expected}"));
}

async fn created(client: &Client, password: &str) -> String {
    let created = client.execute(manual_create(password)).await.unwrap();
    created["id"].as_str().unwrap().to_owned()
}

async fn standalone(dir: &TempDir) -> (Rig, Client, Subscription, Mirror) {
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    (rig, client, stream, mirror)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_keeps_the_password_unless_it_brings_a_new_one_and_delete_erases_it() {
    let dir = TempDir::new();
    let (rig, client, mut stream, mut mirror) = standalone(&dir).await;
    let id = created(&client, FIRST).await;
    let state = until(&mut stream, &mut mirror, registered_manual).await;
    let account = manual(&state).unwrap();
    assert_eq!(account.id, id);
    assert_eq!(account.label, "Home PBX");
    assert_eq!(account.address, MANUAL_AOR);
    assert!(!account.locked);
    let details = account.manual.as_ref().unwrap();
    assert_eq!(
        (details.transport, details.srtp),
        (Transport::Tls, Srtp::Required)
    );
    assert_eq!(stored(&rig.store, &id).as_deref(), Some(FIRST));
    engine_has(&rig, MANUAL_AOR, true).await;

    assert_eq!(client.execute(update(&id, None)).await, Ok(Value::Null));
    let state = until(&mut stream, &mut mirror, |state| {
        manual(state).is_some_and(|account| account.label == "Office")
    })
    .await;
    let details = manual(&state).unwrap().manual.clone().unwrap();
    assert_eq!(
        (details.transport, details.srtp),
        (Transport::Udp, Srtp::Off)
    );
    assert_eq!(stored(&rig.store, &id).as_deref(), Some(FIRST));

    assert_eq!(
        client.execute(update(&id, Some(SECOND))).await,
        Ok(Value::Null)
    );
    assert_eq!(stored(&rig.store, &id).as_deref(), Some(SECOND));
    assert_eq!(
        client.execute(bare("accounts_retry")).await,
        Ok(Value::Null)
    );

    assert_eq!(client.execute(delete(&id)).await, Ok(Value::Null));
    until(&mut stream, &mut mirror, |state| manual(state).is_none()).await;
    assert_eq!(stored(&rig.store, &id), None);
    engine_has(&rig, MANUAL_AOR, false).await;
    assert_eq!(client.execute(delete(&id)).await, Err(ErrorCode::NotFound));
    assert_eq!(
        client.execute(update(&id, None)).await,
        Err(ErrorCode::NotFound)
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_input_rule_refuses_before_anything_is_stored() {
    let dir = TempDir::new();
    let (rig, client, _stream, _mirror) = standalone(&dir).await;
    let valid = json!({
        "label": "Home PBX", "username": "alice", "domain": "pbx.example",
        "transport": "tls", "srtp": "required", "password": FIRST
    });
    let cases = [
        ("password", Value::Null),
        ("password", json!("")),
        ("password", json!("p".repeat(257))),
        ("password", json!("pass\u{1b}word")),
        ("domain", json!("pbx..example")),
        ("domain", json!("pbx.example:5060")),
        ("username", json!("alice smith")),
        ("authUser", json!("al\"ice")),
        ("label", json!("Home\nPBX")),
        ("label", json!("L".repeat(65))),
        ("displayName", json!("Ada\u{202E}")),
        ("port", json!(0)),
    ];
    for (field, value) in cases {
        let mut args = valid.clone();
        if value.is_null() {
            args.as_object_mut().unwrap().remove(field);
        } else {
            args[field] = value;
        }
        let refused = client
            .execute(request(json!({ "cmd": "manual_create", "args": args })))
            .await;
        assert_eq!(refused, Err(ErrorCode::InvalidArgument), "{field}");
    }
    assert!(rig.port.registered.lock().unwrap().is_empty());
    let id = created(&client, FIRST).await;
    let refused = request(json!({
        "cmd": "manual_update",
        "args": { "id": id, "input": {
            "username": "alice", "domain": "-pbx.example", "transport": "tls",
            "srtp": "required", "password": SECOND
        } }
    }));
    assert_eq!(
        client.execute(refused).await,
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(stored(&rig.store, &id).as_deref(), Some(FIRST));
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provisioned_account_cannot_be_changed_through_the_manual_requests() {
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
    let state = until(&mut stream, &mut mirror, |state| {
        state.manual_policy == ManualPolicyWire::Allow
            && state.accounts.iter().any(|account| {
                account.kind == AccountKind::Provisioned
                    && account.status == AccountStatusWire::Registered
            })
    })
    .await;
    assert!(state.accounts[0].locked);
    assert_eq!(
        client.execute(update(LINE_ID, Some(SECOND))).await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(
        client.execute(delete(LINE_ID)).await,
        Err(ErrorCode::NotFound)
    );
    let mut fresh_stream = client.subscribe().await.unwrap();
    let mut fresh = Mirror::new();
    let after = until(&mut fresh_stream, &mut fresh, |_| true).await;
    let provisioned = &after.accounts[0];
    assert_eq!(provisioned.id, LINE_ID);
    assert_eq!(provisioned.kind, AccountKind::Provisioned);
    assert_eq!(provisioned.status, AccountStatusWire::Registered);
    let issuer: Issuer = server.issuer.parse().unwrap();
    let line_password = rig
        .store
        .load(&SecretKey::sip_password(&issuer, LINE_ID))
        .unwrap()
        .map(|secret| secret.expose().to_owned());
    assert_eq!(line_password.as_deref(), Some(LINE_PASSWORD));
    engine_has(&rig, LINE_AOR, true).await;
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deny_takes_manual_accounts_off_the_engine_and_sign_out_brings_them_back() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    *server.fake.manual_accounts.lock().unwrap() = "deny";
    let dir = TempDir::new();
    let (rig, client, mut stream, mut mirror) = standalone(&dir).await;
    let id = created(&client, FIRST).await;
    until(&mut stream, &mut mirror, registered_manual).await;
    engine_has(&rig, MANUAL_AOR, true).await;

    sign_in(&client, &mut stream, &mut mirror, server.issuer()).await;
    let state = until(&mut stream, &mut mirror, |state| {
        state.manual_policy == ManualPolicyWire::Deny
            && manual(state).is_some_and(|account| account.status == AccountStatusWire::OffByPolicy)
    })
    .await;
    let hidden = manual(&state).unwrap();
    assert_eq!(hidden.id, id);
    assert_eq!(hidden.label, "");
    assert!(hidden.manual.is_none());
    engine_has(&rig, MANUAL_AOR, false).await;
    assert_eq!(stored(&rig.store, &id).as_deref(), Some(FIRST));
    assert_eq!(
        client.execute(update(&id, None)).await,
        Err(ErrorCode::Refused)
    );
    assert_eq!(client.execute(delete(&id)).await, Err(ErrorCode::Refused));
    assert_eq!(
        client.execute(manual_create(SECOND)).await,
        Err(ErrorCode::Refused)
    );

    assert_eq!(
        client.execute(bare("session_sign_out")).await,
        Ok(Value::Null)
    );
    let state = until(&mut stream, &mut mirror, |state| {
        state.manual_policy == ManualPolicyWire::Allow && registered_manual(state)
    })
    .await;
    let back = manual(&state).unwrap();
    assert_eq!(back.id, id);
    assert_eq!(back.label, "Home PBX");
    engine_has(&rig, MANUAL_AOR, true).await;
    assert_eq!(stored(&rig.store, &id).as_deref(), Some(FIRST));
    client.shutdown().await;
}
