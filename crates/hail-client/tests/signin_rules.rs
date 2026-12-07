mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use hail_client::wire::{Mirror, SessionKind, SignInStep, WireState};
use hail_client::{Client, ErrorCode, Request, Subscription};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use serde_json::{Value, json};

use support::signin::{
    PASSWORD, SigninServer, answer, bare, choose, code_reply, credentials_step, discover, sign_in,
    signed_in,
};
use support::{Rig, TempDir, quiet, settled, until};

const MAX_ADDRESS_BYTES: usize = 512;
const MAX_VALUES: usize = 16;
const MAX_VALUE_BYTES: usize = 1024;

struct Run {
    client: Client,
    stream: Subscription,
    mirror: Mirror,
    _dir: TempDir,
}

async fn run() -> Run {
    let dir = TempDir::new();
    let rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    Run {
        client,
        stream,
        mirror,
        _dir: dir,
    }
}

async fn current(run: &mut Run) -> WireState {
    while let Some(message) = quiet(&mut run.stream).await {
        run.mirror.apply(message);
    }
    run.mirror.state().unwrap().clone()
}

async fn refused(run: &mut Run, request: Request, code: ErrorCode) -> WireState {
    let before = current(run).await;
    assert_eq!(run.client.execute(request).await, Err(code));
    let after = current(run).await;
    assert_eq!(after.session.kind, before.session.kind);
    assert_eq!(after.sign_in.step, before.sign_in.step);
    assert_eq!(after.sign_in.address, before.sign_in.address);
    assert!(!after.sign_in.busy);
    after
}

fn many_fields(count: usize) -> (u16, Value, Option<u64>) {
    let fields: Vec<Value> = (0..count)
        .map(|index| {
            json!({ "name": format!("f{index:02}"), "kind": "text", "label": "Field", "required": false })
        })
        .collect();
    (
        200,
        json!({ "status": "step", "step": "many", "fields": fields }),
        None,
    )
}

fn values(count: usize, first: &str) -> Request {
    let owned: Vec<(String, String)> = (0..count)
        .map(|index| {
            let value = if index == 0 { first } else { "v" };
            (format!("f{index:02}"), value.to_owned())
        })
        .collect();
    let pairs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    answer("many", &pairs)
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_requests_are_refused_while_a_session_runs() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    let mut run = run().await;
    sign_in(
        &run.client,
        &mut run.stream,
        &mut run.mirror,
        server.issuer(),
    )
    .await;
    for request in [
        discover(server.issuer()),
        choose("local"),
        bare("signin_skip"),
    ] {
        let state = refused(&mut run, request, ErrorCode::Refused).await;
        assert_eq!(state.session.kind, SessionKind::SignedIn);
        assert_eq!(state.sign_in.step, SignInStep::Address);
    }
    assert_eq!(server.fake.discovered.load(Ordering::SeqCst), 1);
    assert!(signed_in(&current(&mut run).await));
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn back_cancel_and_restart_are_refused_while_provisioning_starts() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    server.hold_profile(true);
    let mut run = run().await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    assert_eq!(run.client.execute(choose("local")).await, Ok(Value::Null));
    let login = answer(
        "credentials",
        &[("username", "alice@example.org"), ("password", PASSWORD)],
    );
    assert_eq!(run.client.execute(login).await, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Provisioning
    })
    .await;
    for command in ["signin_back", "signin_cancel", "signin_restart"] {
        let state = refused(&mut run, bare(command), ErrorCode::Refused).await;
        assert_eq!(state.sign_in.step, SignInStep::Provisioning);
    }
    server.hold_profile(false);
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn input_at_its_limit_is_taken_and_one_more_is_invalid() {
    let server = SigninServer::start(vec![many_fields(MAX_VALUES + 1), code_reply()]).await;
    let mut run = run().await;
    let issuer = server.issuer().to_owned();
    let padded = |width: usize| format!("{issuer:<width$}");

    let over = discover(&padded(MAX_ADDRESS_BYTES + 1));
    refused(&mut run, over, ErrorCode::InvalidArgument).await;
    assert_eq!(server.fake.discovered.load(Ordering::SeqCst), 0);
    let within = discover(&padded(MAX_ADDRESS_BYTES));
    assert_eq!(run.client.execute(within).await, Ok(Value::Null));
    assert_eq!(run.client.execute(choose("local")).await, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Challenge && !state.sign_in.busy
    })
    .await;

    let long = "x".repeat(MAX_VALUE_BYTES + 1);
    for over in [values(MAX_VALUES + 1, "v"), values(1, &long)] {
        let state = refused(&mut run, over, ErrorCode::InvalidArgument).await;
        assert_eq!(state.sign_in.challenge.unwrap().step_id, "many");
    }
    assert_eq!(server.fake.answers.lock().unwrap().len(), 1);

    let full = "x".repeat(MAX_VALUE_BYTES);
    assert_eq!(
        run.client.execute(values(MAX_VALUES, &full)).await,
        Ok(Value::Null)
    );
    let answers = server.fake.answers.lock().unwrap().clone();
    assert_eq!(answers.len(), 2);
    assert_eq!(
        answers[1].get("f00").map(String::len),
        Some(MAX_VALUE_BYTES)
    );
    assert!(answers[1].contains_key("f15"));
    assert!(!answers[1].contains_key("f16"));
    run.client.shutdown().await;
}
