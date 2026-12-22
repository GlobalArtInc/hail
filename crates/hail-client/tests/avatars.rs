mod support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use hail_client::wire::{Mirror, SessionKind, WireState};
use hail_client::{Client, SESSION_ISSUER_SETTING, Subscription};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretKind, SecretStore};
use hail_core::avatar::DIR_NAME;
use hail_core::secrets::Backend;
use hail_core::{Core, CoreConfig};
use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use serde_json::Value;

use support::server::{AVATAR, USER_ID};
use support::signin::{AVATAR_BYTES, SigninServer, bare, code_reply, credentials_step, sign_in};
use support::{Rig, TempDir, settled, until};

fn cached(cache: &Path) -> usize {
    std::fs::read_dir(cache.join(DIR_NAME)).map_or(0, Iterator::count)
}

async fn emptied(cache: &Path) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while cached(cache) > 0 {
        assert!(Instant::now() < deadline, "the cached pictures stayed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

type Stream = (Subscription, Mirror);

struct Run {
    server: SigninServer,
    client: Client,
    cache: TempDir,
    _dir: TempDir,
}

async fn signed_in_with_picture() -> (Run, Stream) {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    let dir = TempDir::new();
    let cache = TempDir::new();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.config.cache_dir = Some(cache.path().to_path_buf());
    rig.config.provisioning.fallback_poll_interval = Duration::from_millis(200);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    assert_eq!(client.avatar(USER_ID, AVATAR).await, None);
    assert_eq!(server.fake.pictures.load(Ordering::SeqCst), 0);
    let state = sign_in(&client, &mut stream, &mut mirror, server.issuer()).await;
    let user = state.user.expect("the profile names the user");
    assert_eq!(user.id.as_deref(), Some(USER_ID));
    assert_eq!(user.avatar.as_deref(), Some(AVATAR));
    for _ in 0..2 {
        assert_eq!(
            client.avatar(USER_ID, AVATAR).await.as_deref(),
            Some(AVATAR_BYTES)
        );
    }
    assert_eq!(server.fake.pictures.load(Ordering::SeqCst), 1);
    assert_eq!(cached(cache.path()), 1);
    let run = Run {
        server,
        client,
        cache,
        _dir: dir,
    };
    (run, (stream, mirror))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picture_of_the_signed_in_user_is_cached_and_removed_by_the_sign_out() {
    let (run, _stream) = signed_in_with_picture().await;
    assert_eq!(
        run.client.execute(bare("session_sign_out")).await,
        Ok(Value::Null)
    );
    assert_eq!(cached(run.cache.path()), 0);
    assert_eq!(run.client.avatar(USER_ID, AVATAR).await, None);
    assert_eq!(run.server.fake.pictures.load(Ordering::SeqCst), 1);
    run.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_session_takes_its_cached_pictures_with_it() {
    let (run, (mut stream, mut mirror)) = signed_in_with_picture().await;
    run.server.fake.revoked.store(true, Ordering::SeqCst);
    until(&mut stream, &mut mirror, |state| state.session.revoked).await;
    assert_eq!(run.client.avatar(USER_ID, AVATAR).await, None);
    emptied(run.cache.path()).await;
    assert_eq!(run.server.fake.pictures.load(Ordering::SeqCst), 1);
    run.client.shutdown().await;
}

async fn seed_session(dir: &Path, issuer: &str) {
    let config = CoreConfig::new(dir);
    let core = tokio::task::spawn_blocking(move || Core::start(config))
        .await
        .unwrap()
        .unwrap();
    core.settings()
        .set(SESSION_ISSUER_SETTING, issuer)
        .await
        .unwrap();
    core.shutdown().await.unwrap();
}

fn leave_pictures(cache: &Path, count: usize) {
    let dir = cache.join(DIR_NAME);
    std::fs::create_dir_all(&dir).unwrap();
    for n in 0..count {
        std::fs::write(dir.join(format!("{n:064x}")), b"left by an earlier session").unwrap();
    }
}

async fn restored(rig: &Rig, done: impl Fn(&WireState) -> bool) -> (Client, Stream) {
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    until(&mut stream, &mut mirror, done).await;
    (client, (stream, mirror))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_session_that_is_gone_has_no_cached_picture_left_once_it_is_reported() {
    let dir = TempDir::new();
    let cache = TempDir::new();
    seed_session(dir.path(), "https://gone.example").await;
    leave_pictures(cache.path(), 2000);
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.config.cache_dir = Some(cache.path().to_path_buf());
    let (client, _stream) = restored(&rig, |state| state.session.kind == SessionKind::None).await;
    assert_eq!(cached(cache.path()), 0);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_out_of_a_session_that_could_not_be_restored_wipes_the_cached_pictures() {
    let issuer = SigninServer::start(Vec::new()).await.issuer().to_owned();
    let dir = TempDir::new();
    let cache = TempDir::new();
    seed_session(dir.path(), &issuer).await;
    leave_pictures(cache.path(), 3);
    let store = Arc::new(MemorySecretStore::new());
    let parsed: Issuer = issuer.parse().unwrap();
    store
        .save(
            &SecretKey::new(SecretKind::RefreshToken, &parsed),
            &Secret::new("refresh"),
        )
        .unwrap();
    let mut rig = Rig::new(dir.path(), store, Backend::Memory);
    rig.config.cache_dir = Some(cache.path().to_path_buf());
    let (client, _stream) = restored(&rig, |state| {
        state.session.kind == SessionKind::SignedIn
            && !state.session.reachable
            && state.session.server.is_none()
    })
    .await;
    assert_eq!(cached(cache.path()), 3);
    assert_eq!(
        client.execute(bare("session_sign_out")).await,
        Ok(Value::Null)
    );
    assert_eq!(cached(cache.path()), 0);
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_picture_token_that_is_not_well_formed_reaches_the_state_as_null() {
    let server = SigninServer::start(vec![credentials_step(None), code_reply()]).await;
    *server.fake.avatar.lock().unwrap() = "H0123456789ABCDEF".to_owned();
    let dir = TempDir::new();
    let mut rig = Rig::new(
        dir.path(),
        Arc::new(MemorySecretStore::new()),
        Backend::Memory,
    );
    rig.config.provisioning.fallback_poll_interval = Duration::from_millis(200);
    let client = rig.start().await;
    let mut stream = client.subscribe().await.unwrap();
    let mut mirror = Mirror::new();
    settled(&mut stream, &mut mirror).await;
    let state = sign_in(&client, &mut stream, &mut mirror, server.issuer()).await;
    let user = state.user.expect("the profile names the user");
    assert_eq!(user.id.as_deref(), Some(USER_ID));
    assert_eq!(user.avatar, None);

    *server.fake.avatar.lock().unwrap() = AVATAR.to_owned();
    until(&mut stream, &mut mirror, |state| {
        state.user.as_ref().and_then(|user| user.avatar.as_deref()) == Some(AVATAR)
    })
    .await;
    client.shutdown().await;
}
