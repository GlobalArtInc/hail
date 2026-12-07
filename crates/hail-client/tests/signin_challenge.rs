mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use hail_client::wire::{
    FieldKind, MethodKind, Mirror, ServerWire, SessionKind, SignInFailure, SignInStep, WireState,
};
use hail_client::{Client, ErrorCode, Subscription};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_core::secrets::Backend;
use hail_proto::discovery::Issuer;
use serde_json::Value;

use support::signin::{
    OTP, PASSWORD, SigninServer, answer, bare, choose, code_reply, credentials_step, discover,
    otp_step, rate_limited, signed_in, unknown_step,
};
use support::{Rig, TempDir, WAIT, settled, until};

struct Run {
    rig: Rig,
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
        rig,
        client,
        stream,
        mirror,
        _dir: dir,
    }
}

async fn until_step(run: &mut Run, step: SignInStep) -> WireState {
    until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == step && !state.sign_in.busy
    })
    .await
}

async fn to_challenge(run: &mut Run, server: &SigninServer) {
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    assert_eq!(run.client.execute(choose("local")).await, Ok(Value::Null));
    until_step(run, SignInStep::Challenge).await;
}

fn login(password: &str) -> hail_client::Request {
    answer(
        "credentials",
        &[("username", "alice@example.org"), ("password", password)],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_sign_in_ends_in_registered_lines_of_the_discovered_server() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    let mut run = run().await;
    assert_eq!(
        run.client.execute(discover(server.issuer())).await,
        Ok(Value::Null)
    );
    let found = until_step(&mut run, SignInStep::Methods).await;
    assert_eq!(found.sign_in.domain.as_deref(), Some("127.0.0.1"));
    assert_eq!(found.sign_in.organisation.as_deref(), Some("Fake Org"));
    assert_eq!(found.sign_in.address, server.issuer());
    let kinds: Vec<(&str, MethodKind)> = found
        .sign_in
        .methods
        .iter()
        .map(|method| (method.id.as_str(), method.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("local", MethodKind::Challenge),
            ("sso", MethodKind::Browser),
            ("kerberos", MethodKind::Unsupported)
        ]
    );
    assert_eq!(
        run.client.execute(choose("kerberos")).await,
        Err(ErrorCode::Refused)
    );
    assert_eq!(
        run.client.execute(choose("missing")).await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(run.client.execute(choose("local")).await, Ok(Value::Null));
    let step = until_step(&mut run, SignInStep::Challenge).await;
    let challenge = step.sign_in.challenge.unwrap();
    assert_eq!(challenge.step_id, "credentials");
    let fields: Vec<FieldKind> = challenge.fields.iter().map(|field| field.kind).collect();
    assert_eq!(fields, [FieldKind::Text, FieldKind::Secret]);

    assert_eq!(run.client.execute(login(PASSWORD)).await, Ok(Value::Null));
    let mut steps = Vec::new();
    let state = tokio::time::timeout(WAIT, async {
        loop {
            let state = run.mirror.state().unwrap().clone();
            steps.push(state.sign_in.step);
            if signed_in(&state) {
                return state;
            }
            let message = run.stream.recv().await.unwrap();
            run.mirror.apply(message);
        }
    })
    .await
    .unwrap();
    assert!(steps.contains(&SignInStep::Provisioning), "{steps:?}");
    assert_eq!(
        state.session.server,
        Some(ServerWire {
            domain: "127.0.0.1".to_owned(),
            name: "Fake Org".to_owned(),
            dev_mode: false,
        })
    );
    assert_eq!(
        server.fake.answers.lock().unwrap()[1]
            .get("password")
            .map(String::as_str),
        Some(PASSWORD)
    );
    let issuer: Issuer = server.issuer().parse().unwrap();
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);
    assert!(run.rig.store.load(&key).unwrap().is_some());
    run.client.shutdown().await;
    let stored = support::server::stored_issuer(run._dir.path()).await;
    assert_eq!(stored.as_deref(), Some(server.issuer()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_password_keeps_the_step_with_the_server_error() {
    let server = SigninServer::start(vec![
        credentials_step(None),
        credentials_step(Some("invalid_credentials")),
        code_reply(),
    ])
    .await;
    let mut run = run().await;
    to_challenge(&mut run, &server).await;
    assert_eq!(run.client.execute(login("wrong")).await, Ok(Value::Null));
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state
            .sign_in
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.error.is_some())
    })
    .await;
    assert!(!state.sign_in.busy);
    let error = state.sign_in.challenge.unwrap().error.unwrap();
    assert_eq!(error.code, "invalid_credentials");
    assert_eq!(error.message, "Wrong user name or password");
    let stale = answer("otp", &[("code", "1")]);
    assert_eq!(run.client.execute(stale).await, Err(ErrorCode::NotFound));
    let stray = answer("credentials", &[("username", "a"), ("pin", "1")]);
    assert_eq!(
        run.client.execute(stray).await,
        Err(ErrorCode::InvalidArgument)
    );
    assert_eq!(run.client.execute(login(PASSWORD)).await, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rate_limited_answer_locks_the_step_until_retry_after_has_passed() {
    let server =
        SigninServer::start(vec![credentials_step(None), rate_limited(1), code_reply()]).await;
    let mut run = run().await;
    to_challenge(&mut run, &server).await;
    let started = Instant::now();
    assert_eq!(run.client.execute(login(PASSWORD)).await, Ok(Value::Null));
    let locked = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.failure == Some(SignInFailure::Unavailable)
    })
    .await;
    assert_eq!(locked.sign_in.step, SignInStep::Challenge);
    assert!(locked.sign_in.busy);
    assert_eq!(locked.sign_in.retry_after_secs, Some(1));
    for request in [login(PASSWORD), discover(server.issuer()), choose("local")] {
        assert_eq!(run.client.execute(request).await, Err(ErrorCode::Busy));
    }
    assert_eq!(
        run.mirror.state().unwrap().sign_in.step,
        SignInStep::Challenge
    );
    assert_eq!(
        server
            .fake
            .discovered
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    let unlocked = until(&mut run.stream, &mut run.mirror, |state| {
        !state.sign_in.busy
    })
    .await;
    assert_eq!(unlocked.sign_in.retry_after_secs, None);
    assert!(started.elapsed() >= Duration::from_millis(950));
    assert_eq!(run.client.execute(login(PASSWORD)).await, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    assert_eq!(server.fake.answers.lock().unwrap().len(), 3);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_step_of_a_multi_step_challenge_is_shown_with_its_fields() {
    let server = SigninServer::start(vec![credentials_step(None), otp_step(), code_reply()]).await;
    let mut run = run().await;
    to_challenge(&mut run, &server).await;
    assert_eq!(run.client.execute(login(PASSWORD)).await, Ok(Value::Null));
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state
            .sign_in
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.step_id == "otp")
    })
    .await;
    let challenge = state.sign_in.challenge.unwrap();
    assert_eq!(
        challenge.message.as_deref(),
        Some("Enter the code from your app")
    );
    assert_eq!(challenge.fields[0].kind, FieldKind::Otp);
    assert_eq!(challenge.fields[1].kind, FieldKind::Choice);
    assert!(!challenge.fields[1].required);
    assert_eq!(
        challenge.fields[1].options.as_ref().unwrap()[0].value,
        "sales"
    );
    let code = answer("otp", &[("code", OTP)]);
    assert_eq!(run.client.execute(code).await, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, signed_in).await;
    assert_eq!(
        server.fake.answers.lock().unwrap()[2]
            .get("code")
            .map(String::as_str),
        Some(OTP)
    );
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_this_version_cannot_render_returns_to_the_methods() {
    let server = SigninServer::start(vec![credentials_step(None), unknown_step()]).await;
    let mut run = run().await;
    to_challenge(&mut run, &server).await;
    assert_eq!(run.client.execute(login(PASSWORD)).await, Ok(Value::Null));
    let state = until_step(&mut run, SignInStep::Methods).await;
    assert_eq!(state.sign_in.failure, Some(SignInFailure::NeedsUpdate));
    assert_eq!(state.session.kind, SessionKind::None);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_sign_in_request_while_one_runs_is_busy_and_starts_nothing() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    server.hold_discovery(true);
    let run = run().await;
    let Run {
        client,
        mut stream,
        mut mirror,
        ..
    } = run;
    let client = Arc::new(client);
    let first = tokio::spawn({
        let client = Arc::clone(&client);
        let address = server.issuer().to_owned();
        async move { client.execute(discover(&address)).await }
    });
    let resolving = until(&mut stream, &mut mirror, |state| {
        state.sign_in.step == SignInStep::Resolving && state.sign_in.busy
    })
    .await;
    assert_eq!(resolving.sign_in.domain.as_deref(), Some("127.0.0.1"));
    for request in [discover(server.issuer()), choose("local"), login(PASSWORD)] {
        assert_eq!(client.execute(request).await, Err(ErrorCode::Busy));
    }
    server.hold_discovery(false);
    assert_eq!(first.await.unwrap(), Ok(Value::Null));
    until(&mut stream, &mut mirror, |state| {
        state.sign_in.step == SignInStep::Methods && !state.sign_in.busy
    })
    .await;
    assert_eq!(
        server
            .fake
            .discovered
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_server_fails_the_step_and_back_returns_to_the_address() {
    let mut run = run().await;
    assert_eq!(
        run.client.execute(discover("not a host/")).await,
        Err(ErrorCode::InvalidArgument)
    );
    let gone = SigninServer::start(Vec::new()).await;
    let address = gone.issuer().to_owned();
    drop(gone);
    assert_eq!(
        run.client.execute(discover(&address)).await,
        Ok(Value::Null)
    );
    let state = until_step(&mut run, SignInStep::Failed).await;
    assert_eq!(state.sign_in.failure, Some(SignInFailure::Offline));
    assert_eq!(state.sign_in.domain.as_deref(), Some("127.0.0.1"));
    assert_eq!(
        run.client.execute(bare("signin_back")).await,
        Ok(Value::Null)
    );
    let state = until(&mut run.stream, &mut run.mirror, |state| {
        state.sign_in.step == SignInStep::Address
    })
    .await;
    assert_eq!(state.sign_in.failure, None);
    assert_eq!(state.sign_in.address, "");
    run.client.shutdown().await;
}
