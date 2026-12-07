mod support;

use std::io;
use std::sync::{Arc, Mutex};

use hail_client::wire::{Mirror, SignInStep, WireState};
use hail_client::{Client, ErrorCode, Request, Subscription};
use hail_core::auth::MemorySecretStore;
use hail_core::secrets::Backend;
use serde_json::Value;

use support::server::{LINE_PASSWORD, REFRESH_TOKEN};
use support::signin::{
    ACCESS_TOKEN, AUTH_SESSION, CODE, OTP, PASSWORD, SigninServer, answer, choose, code_reply,
    credentials_step, discover, has_registered_line, otp_step, signed_in,
};
use support::{Rig, TempDir, WAIT};

const WRONG: &str = "wrong-pass-8080";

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

struct Seen(Vec<String>);

impl Seen {
    async fn execute(&mut self, client: &Client, request: Request) -> Result<Value, ErrorCode> {
        self.0.push(format!("{request:?}"));
        let outcome = client.execute(request).await;
        self.0.push(format!("{outcome:?}"));
        outcome
    }

    async fn until(
        &mut self,
        stream: &mut Subscription,
        mirror: &mut Mirror,
        done: impl Fn(&WireState) -> bool,
    ) {
        tokio::time::timeout(WAIT, async {
            while !mirror.state().is_some_and(&done) {
                let message = stream.recv().await.unwrap();
                self.0.push(serde_json::to_string(&message).unwrap());
                self.0.push(format!("{message:?}"));
                mirror.apply(message);
            }
        })
        .await
        .expect("the state did not reach the expected shape");
    }

    async fn drain(&mut self, client: &Client, mut stream: Subscription, mut mirror: Mirror) {
        client.shutdown().await;
        while let Some(message) = stream.recv().await {
            self.0.push(serde_json::to_string(&message).unwrap());
            self.0.push(format!("{message:?}"));
            mirror.apply(message);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn passwords_step_values_and_tokens_stay_out_of_state_stream_logs_and_errors() {
    let captured = Captured(Arc::new(Mutex::new(Vec::new())));
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let server = SigninServer::start(vec![
        credentials_step(None),
        credentials_step(Some("invalid_credentials")),
        otp_step(),
        code_reply(),
    ])
    .await;
    let dir = TempDir::new();
    let store = Arc::new(MemorySecretStore::new());
    let rig = Rig::new(dir.path(), Arc::clone(&store), Backend::Memory);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    let mut seen = Seen(Vec::new());
    let login = |password: &str| {
        answer(
            "credentials",
            &[("username", "alice@example.org"), ("password", password)],
        )
    };

    seen.execute(&client, discover(server.issuer()))
        .await
        .unwrap();
    seen.execute(&client, choose("local")).await.unwrap();
    seen.execute(&client, login(WRONG)).await.unwrap();
    seen.until(&mut stream, &mut mirror, |state| {
        state
            .sign_in
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.error.is_some())
    })
    .await;
    let stale = answer("otp", &[("code", PASSWORD)]);
    assert_eq!(seen.execute(&client, stale).await, Err(ErrorCode::NotFound));
    let stray = answer("credentials", &[("pin", PASSWORD)]);
    assert_eq!(
        seen.execute(&client, stray).await,
        Err(ErrorCode::InvalidArgument)
    );
    seen.execute(&client, login(PASSWORD)).await.unwrap();
    seen.until(&mut stream, &mut mirror, |state| {
        state.sign_in.step == SignInStep::Challenge
            && state
                .sign_in
                .challenge
                .as_ref()
                .is_some_and(|challenge| challenge.step_id == "otp")
    })
    .await;
    seen.execute(&client, answer("otp", &[("code", OTP)]))
        .await
        .unwrap();
    seen.until(&mut stream, &mut mirror, signed_in).await;
    seen.drain(&client, stream, mirror).await;

    let rig = Rig::new(dir.path(), store, Backend::Memory);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    seen.until(&mut stream, &mut mirror, |state| {
        state.session.server.is_some() && has_registered_line(state)
    })
    .await;
    seen.drain(&client, stream, mirror).await;

    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("signed in"), "{log}");
    seen.0.push(log);
    assert_eq!(
        server.fake.answers.lock().unwrap()[1]
            .get("password")
            .map(String::as_str),
        Some(WRONG)
    );
    for text in &seen.0 {
        for secret in [
            PASSWORD,
            WRONG,
            OTP,
            REFRESH_TOKEN,
            ACCESS_TOKEN,
            AUTH_SESSION,
            CODE,
            LINE_PASSWORD,
        ] {
            assert!(!text.contains(secret), "{secret} leaked into {text}");
        }
    }
}
