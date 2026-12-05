mod common;
mod signin_support;
mod tokens_support;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::Mutex;

use hail_proto::Secret;
use hail_proto::auth::{ChallengeRequest, ClientId};
use hail_server::config::SigninConfig;
use hail_server::store::signin_sessions::{BrowserBinding, NewSigninSession};
use hail_server::store::user_passwords::PasswordRecord;
use signin_support::{PASSWORD, SigninHarness, code_of};
use time::OffsetDateTime;
use tracing::level_filters::LevelFilter;
use uuid::Uuid;

static LOGS: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Sink;

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOGS.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const NEW_PASSWORD: &str = "a much better secret";
const GUESS: &str = "guessing-9f2c1";
const HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0$aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaGhhc2g";

#[test]
fn debug_output_of_sign_in_types_hides_passwords_hashes_and_sessions() {
    let record = PasswordRecord {
        user_id: Uuid::now_v7(),
        hash: HASH.to_owned(),
        must_change: true,
        changed_at: OffsetDateTime::now_utc(),
        created_at: OffsetDateTime::now_utc(),
    };
    let session = NewSigninSession {
        hash: [7; 32],
        method_id: "local".to_owned(),
        step: "credentials".to_owned(),
        client_id: "hail-desktop".to_owned(),
        code_challenge: "C".repeat(43),
        device_id: None,
        browser: Some(BrowserBinding {
            redirect_uri: "http://127.0.0.1:5000/cb".to_owned(),
            state: "state".to_owned(),
            csrf_hash: [9; 32],
        }),
        created_at: OffsetDateTime::now_utc(),
        expires_at: OffsetDateTime::now_utc(),
    };
    let inputs = BTreeMap::from([("password".to_owned(), Secret::new(PASSWORD))]);
    let request =
        ChallengeRequest::subsequent(ClientId::Desktop, "local", Secret::new(GUESS), inputs)
            .unwrap();
    let text = format!(
        "{record:?} {session:?} {request:?} {:?}",
        SigninConfig::default()
    );
    for secret in [HASH, "argon2id$", PASSWORD, GUESS, "[7, 7", "[9, 9"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sign_in_logs_never_carry_passwords_hashes_sessions_or_codes() {
    tracing_subscriber::fmt()
        .with_writer(|| Sink)
        .with_ansi(false)
        .with_max_level(LevelFilter::TRACE)
        .init();
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), true).await;
    let mut secrets = vec![
        PASSWORD.to_owned(),
        NEW_PASSWORD.to_owned(),
        GUESS.to_owned(),
    ];
    secrets.push(harness.stored_hash(ada).await);

    let started = harness.start().await;
    secrets.push(started.session.clone());
    for _ in 0..3 {
        harness
            .credentials(&started.session, "ada@example.com", GUESS)
            .await;
    }
    harness
        .credentials(&started.session, "ghost@example.com", GUESS)
        .await;
    harness
        .credentials(&started.session, "ada@example.com", PASSWORD)
        .await;
    let changed = harness
        .submit(
            &started.session,
            &[
                ("new_password", NEW_PASSWORD),
                ("confirm_password", NEW_PASSWORD),
            ],
        )
        .await;
    let code = code_of(&changed);
    secrets.push(code.expose().to_owned());
    let issued = tokens_support::issued(&harness.exchange(&code, &started.verifier).await);
    secrets.push(issued.access.clone());
    secrets.push(issued.refresh.clone());
    secrets.push(harness.stored_hash(ada).await);
    for _ in 0..10 {
        harness.attempt("ghost@example.com", GUESS).await;
        harness.attempt("ada@example.com", GUESS).await;
    }
    harness.finish().await;

    let text = String::from_utf8(LOGS.lock().unwrap().clone()).unwrap();
    assert!(text.contains("paused after repeated failures"), "{text}");
    for secret in &secrets {
        assert!(
            !text.contains(secret.as_str()),
            "a secret leaked into the logs"
        );
    }
    assert!(
        !text.contains("$argon2id$v="),
        "a password hash leaked into the logs"
    );
}
