mod support;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use hail_client::wire::{Applied, ManualPolicyWire, Mirror, SessionKind, UserWire, WireState};
use hail_client::{Client, ErrorCode, SESSION_ISSUER_SETTING, Subscription};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore, SecretStoreError};
use hail_core::history::{HistoryAccount, HistoryKind, NewEntry};
use hail_core::secrets::Backend;
use hail_core::{Core, CoreConfig};
use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use serde_json::Value;

use support::server::{AVATAR, USER_ID};
use support::signin::{SigninServer, bare, code_reply, credentials_step, sign_in};
use support::{Rig, TempDir, quiet, settled, until};

const OTHER: &str = "https://other.example";
const LINE: &str = "line-1";

struct Guarded {
    inner: MemorySecretStore,
    undeletable: Mutex<BTreeSet<SecretKey>>,
}

impl Guarded {
    fn new() -> Arc<Guarded> {
        Arc::new(Guarded {
            inner: MemorySecretStore::new(),
            undeletable: Mutex::new(BTreeSet::new()),
        })
    }

    fn refuse(&self, key: Option<&SecretKey>) {
        let mut undeletable = self
            .undeletable
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        undeletable.clear();
        undeletable.extend(key.cloned());
    }

    fn has(&self, key: &SecretKey) -> bool {
        self.inner.load(key).unwrap().is_some()
    }
}

impl SecretStore for Guarded {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        self.inner.load(key)
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        self.inner.save(key, value)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        let undeletable = self
            .undeletable
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if undeletable.contains(key) {
            return Err(SecretStoreError::Locked);
        }
        self.inner.delete(key)
    }
}

struct Keys {
    token: SecretKey,
    password: SecretKey,
}

fn keys(issuer: &str) -> Keys {
    let issuer: Issuer = issuer.parse().unwrap();
    Keys {
        token: SecretKey::new(SecretKind::RefreshToken, &issuer),
        password: SecretKey::sip_password(&issuer, LINE),
    }
}

struct Run {
    client: Client,
    stream: Subscription,
    mirror: Mirror,
}

async fn start(dir: &TempDir, store: &Arc<Guarded>) -> Run {
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    let opened = Arc::clone(store);
    rig.deps.secret_store =
        Arc::new(move |_| (Arc::clone(&opened) as Arc<dyn SecretStore>, Backend::Memory));
    let client = rig.start().await;
    let stream = client.subscribe().await.unwrap();
    Run {
        client,
        stream,
        mirror: Mirror::new(),
    }
}

async fn latest(run: &mut Run) -> WireState {
    while let Some(message) = quiet(&mut run.stream).await {
        assert_eq!(run.mirror.apply(message), Applied::Updated);
    }
    run.mirror.state().unwrap().clone()
}

fn unrestored(state: &WireState) -> bool {
    state.session.kind == SessionKind::SignedIn
        && !state.session.reachable
        && state.session.server.is_none()
}

fn personal(state: &WireState) -> bool {
    state.session.kind == SessionKind::PersonalOnly
        && state.manual_policy == ManualPolicyWire::Allow
}

fn database(dir: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(dir.join("hail.db")).unwrap()
}

fn pointer(dir: &Path) -> Option<String> {
    let conn = database(dir);
    let mut statement = conn
        .prepare("SELECT value FROM settings WHERE key = ?1")
        .unwrap();
    let mut rows = statement.query([SESSION_ISSUER_SETTING]).unwrap();
    rows.next().unwrap().map(|row| row.get(0).unwrap())
}

fn rows(dir: &Path, issuer: &str) -> [i64; 3] {
    let conn = database(dir);
    [
        "provisioning_profile",
        "provisioning_credential",
        "call_history",
    ]
    .map(|table| {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE issuer = ?1"),
            [issuer],
            |row| row.get(0),
        )
        .unwrap()
    })
}

fn manual_calls(dir: &Path) -> i64 {
    database(dir)
        .query_row(
            "SELECT COUNT(*) FROM call_history WHERE issuer IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn entry(call_id: u64, account: HistoryAccount) -> NewEntry {
    NewEntry {
        call_id,
        account,
        kind: HistoryKind::Answered,
        peer: "sip:100@pbx.example".to_owned(),
        display_name: None,
        started: SystemTime::now() - Duration::from_secs(60 + call_id),
        duration: Duration::from_secs(12),
        connected: true,
        reason: "remote_hangup".to_owned(),
        sip_status: None,
    }
}

async fn seed(dir: &Path, store: &Guarded, stored: &str) {
    let config = CoreConfig::new(dir);
    let core = tokio::task::spawn_blocking(move || Core::start(config))
        .await
        .unwrap()
        .unwrap();
    core.settings()
        .set(SESSION_ISSUER_SETTING, stored)
        .await
        .unwrap();
    for (call_id, account) in [
        (1, HistoryAccount::provisioned(stored, LINE)),
        (2, HistoryAccount::provisioned(OTHER, LINE)),
        (3, HistoryAccount::manual("home")),
    ] {
        assert!(
            core.history()
                .record(entry(call_id, account))
                .await
                .unwrap()
        );
    }
    core.shutdown().await.unwrap();
    let conn = database(dir);
    for issuer in [stored, OTHER] {
        conn.execute(
            "INSERT INTO provisioning_profile (issuer, body, etag, last_contact_ms) \
             VALUES (?1, '{}', NULL, 0)",
            [issuer],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO provisioning_credential (issuer, account_id, auth_user, realm, account_digest) \
             VALUES (?1, ?2, 'auth', NULL, 'digest')",
            [issuer, LINE],
        )
        .unwrap();
        let keys = keys(issuer);
        store.save(&keys.token, &Secret::new("token")).unwrap();
        store
            .save(&keys.password, &Secret::new("password"))
            .unwrap();
    }
}

async fn unreachable_issuer() -> String {
    let gone = SigninServer::start(Vec::new()).await;
    gone.issuer().to_owned()
}

async fn unrestored_run(dir: &TempDir, store: &Arc<Guarded>) -> (Run, String) {
    let issuer = unreachable_issuer().await;
    seed(dir.path(), store, &issuer).await;
    let mut run = start(dir, store).await;
    until(&mut run.stream, &mut run.mirror, unrestored).await;
    (run, issuer)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_out_that_cannot_delete_the_token_fails_until_a_later_one_ends_the_session() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    let dir = TempDir::new();
    let store = Guarded::new();
    let keys = keys(server.issuer());
    let mut run = start(&dir, &store).await;
    settled(&mut run.stream, &mut run.mirror).await;
    sign_in(
        &run.client,
        &mut run.stream,
        &mut run.mirror,
        server.issuer(),
    )
    .await;

    store.refuse(Some(&keys.token));
    let outcome = run.client.execute(bare("session_sign_out")).await;
    assert_eq!(outcome, Err(ErrorCode::Failed));
    assert!(unrestored(&latest(&mut run).await));
    assert_eq!(pointer(dir.path()).as_deref(), Some(server.issuer()));
    assert!(store.has(&keys.token));

    store.refuse(None);
    let outcome = run.client.execute(bare("session_sign_out")).await;
    assert_eq!(outcome, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, personal).await;
    assert_eq!(pointer(dir.path()), None);
    assert!(!store.has(&keys.token));
    assert_eq!(server.fake.revokes.load(Ordering::SeqCst), 1);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_out_without_the_server_wipes_every_part_of_its_issuer_and_nothing_else() {
    let dir = TempDir::new();
    let store = Guarded::new();
    let (mut run, issuer) = unrestored_run(&dir, &store).await;
    let (own, other) = (keys(&issuer), keys(OTHER));

    let outcome = run.client.execute(bare("session_sign_out")).await;
    assert_eq!(outcome, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, personal).await;
    assert!(!store.has(&own.password));
    assert!(!store.has(&own.token));
    assert_eq!(rows(dir.path(), &issuer), [0, 0, 0]);
    assert_eq!(pointer(dir.path()), None);
    assert!(store.has(&other.password));
    assert!(store.has(&other.token));
    assert_eq!(rows(dir.path(), OTHER), [1, 1, 1]);
    assert_eq!(manual_calls(dir.path()), 1);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_partial_offline_sign_out_fails_keeps_the_session_and_a_retry_completes_it() {
    let dir = TempDir::new();
    let store = Guarded::new();
    let (mut run, issuer) = unrestored_run(&dir, &store).await;
    let own = keys(&issuer);

    for stuck in [&own.password, &own.token] {
        store.refuse(Some(stuck));
        let outcome = run.client.execute(bare("session_sign_out")).await;
        assert_eq!(outcome, Err(ErrorCode::Failed));
        assert!(unrestored(&latest(&mut run).await));
        assert_eq!(pointer(dir.path()).as_deref(), Some(issuer.as_str()));
        assert!(store.has(stuck));
        assert!(store.has(&own.token));
    }
    assert!(!store.has(&own.password));

    store.refuse(None);
    let outcome = run.client.execute(bare("session_sign_out")).await;
    assert_eq!(outcome, Ok(Value::Null));
    until(&mut run.stream, &mut run.mirror, personal).await;
    assert!(!store.has(&own.token));
    assert_eq!(rows(dir.path(), &issuer), [0, 0, 0]);
    assert_eq!(pointer(dir.path()), None);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_without_a_stored_session_is_left_in_the_store() {
    let dir = TempDir::new();
    let store = Guarded::new();
    let orphan = keys("https://orphan.example");
    store.save(&orphan.token, &Secret::new("token")).unwrap();
    let mut run = start(&dir, &store).await;
    let state = settled(&mut run.stream, &mut run.mirror).await;
    assert_eq!(state.session.kind, SessionKind::None);
    assert!(store.has(&orphan.token));
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_of_the_profile_is_in_the_state_while_signed_in_and_gone_after_sign_out() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    let dir = TempDir::new();
    let store = Guarded::new();
    let mut run = start(&dir, &store).await;
    let first = settled(&mut run.stream, &mut run.mirror).await;
    assert_eq!(first.user, None);
    let state = sign_in(
        &run.client,
        &mut run.stream,
        &mut run.mirror,
        server.issuer(),
    )
    .await;
    assert_eq!(
        state.user,
        Some(UserWire {
            name: "Alice Example".to_owned(),
            email: "alice@example.org".to_owned(),
            id: Some(USER_ID.to_owned()),
            avatar: Some(AVATAR.to_owned()),
        })
    );

    let outcome = run.client.execute(bare("session_sign_out")).await;
    assert_eq!(outcome, Ok(Value::Null));
    let after = until(&mut run.stream, &mut run.mirror, personal).await;
    assert_eq!(after.user, None);
    run.client.shutdown().await;
}
