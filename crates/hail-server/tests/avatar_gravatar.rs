mod admin_crud_support;
mod avatar_support;
mod common;
mod signin_support;
mod tokens_support;

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use admin_crud_support::Crud;
use avatar_support::{
    CURRENT, MISSING_VERSION, Raw, STALE, admin_request, assert_admin_missing, assert_missing,
    client_path, coloured_png, raw,
};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Method, Request, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use futures_util::{StreamExt, stream};
use hail_server::api::{CredentialsApi, DIRECTORY_PATH, PROFILE_PATH};
use hail_server::avatar::gravatar::{self, GravatarResolver, Upstream};
use hail_server::config::{AvatarsConfig, CredentialsConfig, DiscoveryConfig};
use hail_server::discovery::DiscoveryState;
use hail_server::http;
use hail_server::oauth::OAuthState;
use hail_server::serve::Servers;
use hail_server::store::avatars::{self, NewUpload, Sources};
use hail_server::tokens::{ManualClock, TokenService};
use image::{GenericImageView, ImageFormat};
use serde_json::Value;
use sha2::{Digest, Sha256};
use signin_support::PASSWORD;
use sqlx::PgPool;
use tokens_support::{DESKTOP_CLIENT, Harness, ISSUER, app_state, limits, serve_router};
use uuid::Uuid;

const TIMEOUT: Duration = Duration::from_millis(400);
const UPLOADED: &str = "h0123456789abcdef";
const UPLOADED_IMAGE: &[u8] = b"\xff\xd8\xff\xe0uploaded\xff\xd9";
const CHUNK: &[u8] = &[0; 16 * 1024];

#[derive(Clone)]
enum Answer {
    Picture(&'static str, Vec<u8>),
    Status(StatusCode, &'static [(&'static str, &'static str)]),
    Slow(Duration),
    Endless,
    Announced,
    Trickle(Duration, usize),
}

struct Fake {
    scripts: Mutex<HashMap<String, VecDeque<Answer>>>,
    otherwise: Mutex<Answer>,
    seen: Mutex<Vec<String>>,
    running: AtomicUsize,
    most: AtomicUsize,
    produced: AtomicUsize,
}

struct Running<'a>(&'a AtomicUsize);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn answer(State(fake): State<Arc<Fake>>, uri: Uri) -> Response {
    fake.seen.lock().unwrap().push(uri.to_string());
    let now = fake.running.fetch_add(1, Ordering::SeqCst) + 1;
    fake.most.fetch_max(now, Ordering::SeqCst);
    let _running = Running(&fake.running);
    let hash = uri.path().rsplit('/').next().unwrap_or_default().to_owned();
    let scripted = fake
        .scripts
        .lock()
        .unwrap()
        .get_mut(&hash)
        .and_then(VecDeque::pop_front);
    let chosen = scripted.unwrap_or_else(|| fake.otherwise.lock().unwrap().clone());
    match chosen {
        Answer::Picture(content_type, bytes) => {
            ([(header::CONTENT_TYPE, content_type)], bytes).into_response()
        }
        Answer::Status(status, headers) => {
            let mut response = status.into_response();
            for (name, value) in headers {
                response.headers_mut().insert(*name, value.parse().unwrap());
            }
            response
        }
        Answer::Slow(delay) => {
            tokio::time::sleep(delay).await;
            StatusCode::NOT_FOUND.into_response()
        }
        Answer::Endless => {
            let body = stream::repeat(Ok::<Bytes, Infallible>(Bytes::from_static(CHUNK)));
            (
                [(header::CONTENT_TYPE, "image/png")],
                Body::from_stream(body),
            )
                .into_response()
        }
        Answer::Announced => {
            let announced = 2 * gravatar::MAX_RESPONSE_BYTES;
            let counter = fake.clone();
            let body = stream::iter(0..announced / CHUNK.len()).then(move |_| {
                let counter = counter.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    counter.produced.fetch_add(CHUNK.len(), Ordering::SeqCst);
                    Ok::<Bytes, Infallible>(Bytes::from_static(CHUNK))
                }
            });
            (
                [
                    (header::CONTENT_TYPE, "image/png".to_owned()),
                    (header::CONTENT_LENGTH, announced.to_string()),
                ],
                Body::from_stream(body),
            )
                .into_response()
        }
        Answer::Trickle(interval, chunks) => {
            let body = stream::iter(0..chunks).then(move |_| async move {
                tokio::time::sleep(interval).await;
                Ok::<Bytes, Infallible>(Bytes::from_static(CHUNK))
            });
            (
                [(header::CONTENT_TYPE, "image/png")],
                Body::from_stream(body),
            )
                .into_response()
        }
    }
}

struct FakeGravatar {
    fake: Arc<Fake>,
    base: url::Url,
    _servers: Servers,
}

impl FakeGravatar {
    async fn start(otherwise: Answer) -> FakeGravatar {
        let fake = Arc::new(Fake {
            scripts: Mutex::new(HashMap::new()),
            otherwise: Mutex::new(otherwise),
            seen: Mutex::new(Vec::new()),
            running: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            produced: AtomicUsize::new(0),
        });
        let router = Router::new().fallback(answer).with_state(fake.clone());
        let (address, servers) = serve_router(router).await;
        FakeGravatar {
            fake,
            base: format!("http://{address}/avatar/").parse().unwrap(),
            _servers: servers,
        }
    }

    fn then(&self, email: &str, answer: Answer) {
        let mut scripts = self.fake.scripts.lock().unwrap();
        scripts.entry(hash_of(email)).or_default().push_back(answer);
    }

    fn always(&self, answer: Answer) {
        *self.fake.otherwise.lock().unwrap() = answer;
    }

    fn requests(&self) -> Vec<String> {
        self.fake.seen.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.fake.seen.lock().unwrap().len()
    }

    fn resolver(&self, tokens: &TokenService) -> GravatarResolver {
        GravatarResolver::new(
            tokens.clone(),
            Upstream::local(self.base.clone(), TIMEOUT).unwrap(),
        )
    }
}

fn hash_of(email: &str) -> String {
    Sha256::digest(email.trim().to_lowercase().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn version_of(email: &str) -> String {
    format!("g{}", &hash_of(email)[..16])
}

fn limited(headers: &'static [(&'static str, &'static str)]) -> Answer {
    Answer::Status(StatusCode::TOO_MANY_REQUESTS, headers)
}

fn picture() -> Answer {
    Answer::Picture("image/png", coloured_png(80, 80, [30, 90, 200]))
}

fn app(tokens: &TokenService, pool: &PgPool, gravatar: bool) -> Router {
    let mut config = DiscoveryConfig::new(ISSUER.parse().unwrap());
    config.gravatar = gravatar;
    let mut state = app_state(pool.clone());
    state.discovery = DiscoveryState::without_methods(config);
    http::app_router_with(
        state,
        OAuthState::new(tokens.clone(), limits(10_000, 100_000)),
        CredentialsApi::new(&CredentialsConfig::default()),
        true,
    )
}

async fn get(router: &Router, access: &str, path: &str, extra: &[(&str, &str)]) -> Raw {
    let mut builder = Request::get(path)
        .header("Hail-Client", DESKTOP_CLIENT)
        .header(header::AUTHORIZATION, format!("Bearer {access}"));
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    raw(router, builder.body(Body::empty()).unwrap()).await
}

async fn tokens_of(router: &Router, access: &str, user: Uuid) -> (Option<String>, Option<String>) {
    let page = get(router, access, DIRECTORY_PATH, &[]).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.summary());
    let entries = page.json()["entries"].as_array().unwrap().clone();
    let entry = entries
        .iter()
        .find(|entry| entry["id"] == Value::String(user.to_string()))
        .unwrap()
        .clone();
    let profile = get(router, access, PROFILE_PATH, &[]).await;
    assert_eq!(profile.status, StatusCode::OK, "{}", profile.summary());
    let token = |value: &Value| value.as_str().map(str::to_owned);
    (
        token(&entry["avatar"]),
        token(&profile.json()["user"]["avatar"]),
    )
}

fn both(version: &str) -> (Option<String>, Option<String>) {
    (Some(version.to_owned()), Some(version.to_owned()))
}

async fn row(pool: &PgPool, user: Uuid) -> Option<(bool, bool)> {
    sqlx::query_as(
        "select image is not null, failed_at is not null from user_avatar \
         where user_id = $1 and source = 'gravatar'",
    )
    .bind(user)
    .fetch_optional(pool)
    .await
    .unwrap()
}

async fn profile_events(pool: &PgPool, user: Uuid) -> i64 {
    sqlx::query_scalar("select count(*) from event where user_id = $1 and kind = 'profile_changed'")
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn stored_pictures(pool: &PgPool, users: &[Uuid]) -> Vec<(Uuid, Vec<u8>, String, String)> {
    sqlx::query_as(
        "select user_id, image, etag, version from user_avatar \
         where user_id = any($1) and source = 'gravatar' order by user_id",
    )
    .bind(users)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn disable(pool: &PgPool, user: Uuid) {
    sqlx::query("update app_user set status = 'disabled' where id = $1")
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
}

fn advance(clock: &ManualClock, seconds: i64) {
    clock.advance(time::Duration::seconds(seconds));
}

async fn signed_in(h: &Harness, email: &str) -> (Uuid, String) {
    let user = h.user(email).await;
    let access = h.sign_in(user, None).await.access;
    (user, access)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn with_gravatar_off_no_token_appears_and_nothing_reaches_the_upstream() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    assert_eq!(fake.resolver(&h.tokens).pass().await.unwrap().stored, 1);
    let version = version_of("ada@own.test");
    let path = client_path(ada, &format!("?v={version}"));
    let on = app(&h.tokens, &h.pool, true);
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    assert_eq!(get(&on, &access, &path, &[]).await.status, StatusCode::OK);

    let off = app(&h.tokens, &h.pool, false);
    assert_eq!(tokens_of(&off, &access, ada).await, (None, None));
    assert_missing(&get(&off, &access, &path, &[]).await, MISSING_VERSION);
    let held = get(&off, &access, &path, &[("If-None-Match", "\"anything\"")]).await;
    assert_missing(&held, MISSING_VERSION);
    let config = AvatarsConfig { gravatar: false };
    assert!(gravatar::resolver(&config, &h.tokens).unwrap().is_none());
    assert_eq!(fake.count(), 1);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_found_picture_is_stored_in_the_same_transaction_as_its_event_and_served_everywhere() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let on = app(&h.tokens, &h.pool, true);
    assert_eq!(tokens_of(&on, &access, ada).await, (None, None));
    assert_eq!(fake.count(), 0);

    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    let hash = hash_of("ada@own.test");
    assert_eq!(fake.requests(), [format!("/avatar/{hash}?s=256&d=404&r=g")]);
    let version = version_of("ada@own.test");
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    let path = client_path(ada, &format!("?v={version}"));
    let served = get(&on, &access, &path, &[]).await;
    assert_eq!(served.status, StatusCode::OK, "{}", served.summary());
    assert_eq!(served.header(header::CONTENT_TYPE), Some("image/jpeg"));
    assert_eq!(served.header(header::CACHE_CONTROL), Some(STALE));
    assert_eq!(
        served.header(header::X_CONTENT_TYPE_OPTIONS),
        Some("nosniff")
    );
    assert_eq!(
        served.header(header::CONTENT_SECURITY_POLICY),
        Some("default-src 'none'")
    );
    let decoded = image::load_from_memory_with_format(&served.body, ImageFormat::Jpeg).unwrap();
    assert_eq!(decoded.dimensions(), (256, 256));
    let tag = served.header(header::ETAG).unwrap().to_owned();
    assert!(tag.starts_with(&format!("\"{version}.")), "{tag}");
    let held = get(&on, &access, &path, &[("If-None-Match", &tag)]).await;
    assert_eq!(held.status, StatusCode::NOT_MODIFIED);
    assert_eq!(held.header(header::CACHE_CONTROL), Some(STALE));

    let (picture_tx, event_tx): (String, String) = sqlx::query_as(
        "select (select xmin::text from user_avatar where user_id = $1 and source = 'gravatar'), \
         (select xmin::text from event where user_id = $1 and kind = 'profile_changed')",
    )
    .bind(ada)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(picture_tx, event_tx);
    assert_eq!(profile_events(&h.pool, ada).await, 1);
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    assert_eq!(fake.count(), 1);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_missing_picture_is_remembered_for_a_day_and_a_negative_recheck_removes_the_token() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Status(StatusCode::NOT_FOUND, &[])).await;
    fake.then("ada@own.test", picture());
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    let on = app(&h.tokens, &h.pool, true);
    let resolver = fake.resolver(&h.tokens);
    let first = resolver.pass().await.unwrap();
    assert_eq!((first.stored, first.absent), (1, 1));
    assert_eq!(row(&h.pool, bob).await, Some((false, false)));
    assert_eq!(profile_events(&h.pool, bob).await, 0);
    let version = version_of("ada@own.test");
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));

    advance(&h.clock, 24 * 3600);
    assert_eq!(resolver.pass().await.unwrap().absent, 2);
    let access = h.sign_in(ada, None).await.access;
    assert_eq!(tokens_of(&on, &access, ada).await, (None, None));
    assert_eq!(row(&h.pool, ada).await, Some((false, false)));
    assert_eq!(profile_events(&h.pool, ada).await, 2);
    let gone = get(
        &on,
        &access,
        &client_path(ada, &format!("?v={version}")),
        &[],
    )
    .await;
    assert_missing(&gone, MISSING_VERSION);

    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 24 * 3600 - 60);
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 120);
    assert_eq!(resolver.pass().await.unwrap().absent, 2);
    assert_eq!(fake.count(), 6);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_upload_wins_and_removing_it_falls_back_to_a_fresh_gravatar_without_a_refetch() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let upload = NewUpload {
        image: UPLOADED_IMAGE,
        version: UPLOADED,
        updated_by: ada,
    };
    let mut connection = h.pool.acquire().await.unwrap();
    avatars::set_upload(&mut connection, &h.scope, ada, &upload)
        .await
        .unwrap();
    let on = app(&h.tokens, &h.pool, true);
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap(), gravatar::Pass::default());
    assert_eq!(fake.count(), 0);

    avatars::clear_upload(&mut connection, &h.scope, ada)
        .await
        .unwrap();
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    let version = version_of("ada@own.test");
    let gravatar_path = client_path(ada, &format!("?v={version}"));
    let from_gravatar = get(&on, &access, &gravatar_path, &[]).await.body;

    avatars::set_upload(&mut connection, &h.scope, ada, &upload)
        .await
        .unwrap();
    assert_eq!(tokens_of(&on, &access, ada).await, both(UPLOADED));
    let uploaded = get(
        &on,
        &access,
        &client_path(ada, &format!("?v={UPLOADED}")),
        &[],
    )
    .await;
    assert_eq!(uploaded.header(header::CACHE_CONTROL), Some(CURRENT));
    assert_eq!(uploaded.body, UPLOADED_IMAGE);
    let shadowed = get(&on, &access, &gravatar_path, &[]).await;
    assert_eq!(shadowed.body, UPLOADED_IMAGE);

    avatars::clear_upload(&mut connection, &h.scope, ada)
        .await
        .unwrap();
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    assert_eq!(
        get(&on, &access, &gravatar_path, &[]).await.body,
        from_gravatar
    );
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    assert_eq!(fake.count(), 1);
    drop(connection);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_failed_fetch_is_retried_after_ten_minutes_and_not_before() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    fake.then("ada@own.test", Answer::Slow(Duration::from_millis(1500)));
    fake.then(
        "ada@own.test",
        Answer::Status(StatusCode::SERVICE_UNAVAILABLE, &[]),
    );
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let on = app(&h.tokens, &h.pool, true);
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().failed, 1);
    assert_eq!(row(&h.pool, ada).await, Some((false, true)));
    assert_eq!(tokens_of(&on, &access, ada).await, (None, None));
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 10 * 60 - 1);
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 2);
    assert_eq!(resolver.pass().await.unwrap().failed, 1);
    advance(&h.clock, 10 * 60 + 1);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    assert_eq!(row(&h.pool, ada).await, Some((true, false)));
    let access = h.sign_in(ada, None).await.access;
    let version = version_of("ada@own.test");
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    assert_eq!(fake.count(), 3);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn concurrent_passes_on_one_or_several_replicas_fetch_a_user_once() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Slow(Duration::from_millis(300))).await;
    h.user("ada@own.test").await;
    let first = fake.resolver(&h.tokens);
    let second = fake.resolver(&h.tokens);
    let (a, b, c) = tokio::join!(first.pass(), first.pass(), second.pass());
    let fetched = [a, b, c].map(|pass| pass.unwrap().fetched());
    assert_eq!(fetched.iter().sum::<usize>(), 1, "{fetched:?}");
    assert_eq!(fake.count(), 1);

    h.user("bob@own.test").await;
    advance(&h.clock, 25 * 3600);
    let now = h.tokens.now();
    let cutoffs = avatars::GravatarCutoffs {
        retry_failed_until: now - gravatar::RETRY_AFTER_FAILURE,
        refresh_checked_until: now - gravatar::FRESH_FOR,
    };
    let due = avatars::gravatar_due(&h.pool, &h.scope, &cutoffs, 10)
        .await
        .unwrap();
    let mut kinds: Vec<bool> = due.iter().map(|candidate| candidate.stored).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, [false, true]);
    for candidate in due {
        let (one, two) = tokio::join!(
            avatars::claim_gravatar(&h.pool, &h.scope, candidate, &cutoffs, now),
            avatars::claim_gravatar(&h.pool, &h.scope, candidate, &cutoffs, now),
        );
        let claimed = [one.unwrap().is_some(), two.unwrap().is_some()];
        assert_eq!(
            claimed.iter().filter(|won| **won).count(),
            1,
            "{candidate:?}"
        );
    }
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn at_most_four_fetches_run_at_once() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Slow(Duration::from_millis(200))).await;
    for index in 0..gravatar::BATCH {
        h.user(&format!("user{index}@own.test")).await;
    }
    let pass = fake.resolver(&h.tokens).pass().await.unwrap();
    assert_eq!(pass.absent, gravatar::BATCH);
    assert_eq!(fake.count(), gravatar::BATCH);
    assert_eq!(fake.fake.most.load(Ordering::SeqCst), 4);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn at_most_120_fetches_go_out_in_a_minute() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Status(StatusCode::NOT_FOUND, &[])).await;
    for index in 0..130 {
        h.user(&format!("user{index}@own.test")).await;
    }
    let resolver = fake.resolver(&h.tokens);
    for _ in 0..7 {
        resolver.pass().await.unwrap();
    }
    assert_eq!(fake.count(), 120);
    advance(&h.clock, 61);
    assert_eq!(resolver.pass().await.unwrap().absent, 10);
    assert_eq!(fake.count(), 130);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_429_pauses_every_fetch_for_its_retry_after_capped_at_an_hour() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Status(StatusCode::NOT_FOUND, &[])).await;
    fake.then("ada@own.test", limited(&[("retry-after", "120")]));
    fake.then("bob@own.test", limited(&[("retry-after", "999999")]));
    h.user("ada@own.test").await;
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().limited, 1);
    h.user("bob@own.test").await;
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 119);
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 2);
    assert_eq!(resolver.pass().await.unwrap().limited, 1);
    h.user("cy@own.test").await;
    advance(&h.clock, 3599);
    assert_eq!(resolver.pass().await.unwrap().fetched(), 0);
    advance(&h.clock, 2);
    assert_eq!(resolver.pass().await.unwrap().absent, 3);
    assert_eq!(fake.count(), 5);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_changed_email_hides_the_old_picture_and_fetches_the_new_one() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let on = app(&h.tokens, &h.pool, true);
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    let old = version_of("ada@own.test");
    sqlx::query("update app_user set email = 'ada.lovelace@own.test' where id = $1")
        .bind(ada)
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(tokens_of(&on, &access, ada).await, (None, None));
    let hidden = get(&on, &access, &client_path(ada, &format!("?v={old}")), &[]).await;
    assert_missing(&hidden, MISSING_VERSION);

    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    let hash = hash_of("ada.lovelace@own.test");
    assert_eq!(
        fake.requests().last().unwrap(),
        &format!("/avatar/{hash}?s=256&d=404&r=g")
    );
    let new = version_of("ada.lovelace@own.test");
    assert_eq!(tokens_of(&on, &access, ada).await, both(&new));
    assert_eq!(profile_events(&h.pool, ada).await, 2);
    assert_eq!(fake.count(), 2);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn answers_that_are_not_a_small_png_jpeg_or_webp_leave_no_picture() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let png = coloured_png(80, 80, [30, 90, 200]);
    fake.then("big@own.test", Answer::Endless);
    fake.then("html@own.test", Answer::Picture("text/html", png));
    fake.then(
        "junk@own.test",
        Answer::Picture("image/png", b"\x89PNG\r\n\x1a\nnot a picture".to_vec()),
    );
    fake.then(
        "moved@own.test",
        Answer::Status(StatusCode::FOUND, &[("location", "/elsewhere/picture.png")]),
    );
    let mut users = Vec::new();
    for email in ["big", "html", "junk", "moved"] {
        users.push(h.user(&format!("{email}@own.test")).await);
    }
    let pass = fake.resolver(&h.tokens).pass().await.unwrap();
    assert_eq!(pass.refused, 4, "{pass:?}");
    for user in users {
        assert_eq!(row(&h.pool, user).await, Some((false, false)), "{user}");
    }
    assert_eq!(fake.count(), 4);
    assert!(
        fake.requests()
            .iter()
            .all(|request| request.starts_with("/avatar/"))
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_stale_picture_is_served_from_the_table_and_kept_when_a_refresh_fails() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let on = app(&h.tokens, &h.pool, true);
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    let version = version_of("ada@own.test");
    let path = client_path(ada, &format!("?v={version}"));
    let fresh = get(&on, &access, &path, &[]).await.body;

    sqlx::query(
        "update user_avatar set checked_at = checked_at - interval '25 hours' \
         where user_id = $1 and source = 'gravatar'",
    )
    .bind(ada)
    .execute(&h.pool)
    .await
    .unwrap();
    let stale = get(&on, &access, &path, &[]).await;
    assert_eq!(stale.status, StatusCode::OK);
    assert_eq!(stale.body, fresh);
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    assert_eq!(fake.count(), 1);

    fake.always(Answer::Status(StatusCode::BAD_GATEWAY, &[]));
    assert_eq!(resolver.pass().await.unwrap().failed, 1);
    assert_eq!(row(&h.pool, ada).await, Some((true, true)));
    assert_eq!(get(&on, &access, &path, &[]).await.body, fresh);
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    assert_eq!(profile_events(&h.pool, ada).await, 1);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_console_shows_and_serves_uploaded_pictures_only() {
    let crud = Crud::new().await;
    let fake = FakeGravatar::start(picture()).await;
    let bob = crud.h.user("bob@own.test", Some(PASSWORD), false).await;
    let pass = fake.resolver(&crud.h.tokens).pass().await.unwrap();
    assert_eq!(pass.stored, 2);
    let access = crud.h.sign_in("bob@own.test", PASSWORD).await.access;
    let on = app(&crud.h.tokens, &crud.h.pool, true);
    let version = version_of("bob@own.test");
    let served = get(
        &on,
        &access,
        &client_path(bob, &format!("?v={version}")),
        &[],
    )
    .await;
    assert_eq!(served.status, StatusCode::OK);

    let detail = crud.get(&format!("/users/{bob}")).await;
    assert_eq!(detail.status, StatusCode::OK);
    assert!(detail.body.get("avatar").is_none(), "{}", detail.body);
    let list = crud.get("/users").await;
    for item in list.body["items"].as_array().unwrap() {
        assert!(item.get("avatar").is_none(), "{item}");
    }
    for query in [String::new(), format!("?v={version}")] {
        let path = format!("/users/{bob}/avatar{query}");
        let request = admin_request(&crud.console, Method::GET, &path, None, Body::empty());
        assert_admin_missing(&raw(&crud.h.router, request).await);
    }
    crud.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_unusable_answer_keeps_a_stored_picture_and_checks_again_in_a_day() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let emails = ["forbidden", "moved", "html", "junk"].map(|name| format!("{name}@own.test"));
    let mut users = Vec::new();
    for email in &emails {
        users.push(h.user(email).await);
    }
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().stored, 4);
    let pictures = stored_pictures(&h.pool, &users).await;
    let sources = Sources::UploadsThenGravatar;
    let held = avatars::tokens(&h.pool, &h.scope, &users, sources)
        .await
        .unwrap();
    assert_eq!(held.len(), 4);

    fake.then(&emails[0], Answer::Status(StatusCode::FORBIDDEN, &[]));
    fake.then(
        &emails[1],
        Answer::Status(
            StatusCode::MOVED_PERMANENTLY,
            &[("location", "/elsewhere/picture.png")],
        ),
    );
    fake.then(
        &emails[2],
        Answer::Picture("text/html", coloured_png(80, 80, [200, 40, 40])),
    );
    fake.then(
        &emails[3],
        Answer::Picture("image/png", b"\x89PNG\r\n\x1a\nnot a picture".to_vec()),
    );
    advance(&h.clock, 25 * 3600);
    let pass = resolver.pass().await.unwrap();
    assert_eq!(pass.refused, 4, "{pass:?}");
    assert_eq!(stored_pictures(&h.pool, &users).await, pictures);
    let after = avatars::tokens(&h.pool, &h.scope, &users, sources)
        .await
        .unwrap();
    assert_eq!(after, held);
    for user in &users {
        assert_eq!(row(&h.pool, *user).await, Some((true, false)), "{user}");
        assert_eq!(profile_events(&h.pool, *user).await, 1, "{user}");
    }

    advance(&h.clock, 3600);
    assert_eq!(resolver.pass().await.unwrap(), gravatar::Pass::default());
    assert_eq!(fake.count(), 8);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_disabled_user_is_never_fetched() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    disable(&h.pool, ada).await;
    let resolver = fake.resolver(&h.tokens);
    let first = resolver.pass().await.unwrap();
    assert_eq!((first.stored, first.skipped), (1, 0), "{first:?}");
    assert_eq!(row(&h.pool, ada).await, None);

    disable(&h.pool, bob).await;
    advance(&h.clock, 25 * 3600);
    assert_eq!(resolver.pass().await.unwrap(), gravatar::Pass::default());
    let hash = hash_of("bob@own.test");
    assert_eq!(fake.requests(), [format!("/avatar/{hash}?s=256&d=404&r=g")]);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_refresh_with_new_bytes_replaces_the_picture_and_tells_clients_once() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let (ada, access) = signed_in(&h, "ada@own.test").await;
    let on = app(&h.tokens, &h.pool, true);
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    let version = version_of("ada@own.test");
    let path = client_path(ada, &format!("?v={version}"));
    let first = get(&on, &access, &path, &[]).await;
    let first_tag = first.header(header::ETAG).unwrap().to_owned();

    advance(&h.clock, 25 * 3600);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    assert_eq!(profile_events(&h.pool, ada).await, 1);
    let access = h.sign_in(ada, None).await.access;
    let same = get(&on, &access, &path, &[]).await;
    assert_eq!(same.header(header::ETAG), Some(first_tag.as_str()));
    assert_eq!(same.body, first.body);

    fake.always(Answer::Picture(
        "image/png",
        coloured_png(80, 80, [200, 40, 40]),
    ));
    advance(&h.clock, 25 * 3600);
    assert_eq!(resolver.pass().await.unwrap().stored, 1);
    assert_eq!(profile_events(&h.pool, ada).await, 2);
    let access = h.sign_in(ada, None).await.access;
    assert_eq!(tokens_of(&on, &access, ada).await, both(&version));
    let changed = get(&on, &access, &path, &[]).await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_ne!(changed.body, first.body);
    let changed_tag = changed.header(header::ETAG).unwrap().to_owned();
    assert_ne!(changed_tag, first_tag);
    assert!(
        changed_tag.starts_with(&format!("\"{version}.")),
        "{changed_tag}"
    );
    let held = get(&on, &access, &path, &[("If-None-Match", &first_tag)]).await;
    assert_eq!(held.status, StatusCode::OK);
    assert_eq!(fake.count(), 3);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_hash_is_of_the_trimmed_lower_cased_address() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(picture()).await;
    let ada = h.user("ada@own.test").await;
    sqlx::query("update app_user set email = $2 where id = $1")
        .bind(ada)
        .bind("\t Ada@Own.TEST \n")
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(fake.resolver(&h.tokens).pass().await.unwrap().stored, 1);
    let hash = hash_of("ada@own.test");
    assert_eq!(fake.requests(), [format!("/avatar/{hash}?s=256&d=404&r=g")]);
    let sources = Sources::UploadsThenGravatar;
    let token = avatars::token(&h.pool, &h.scope, ada, sources)
        .await
        .unwrap();
    assert_eq!(token, Some(version_of("ada@own.test")));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_announced_length_over_the_cap_is_refused_before_the_body_is_read() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Announced).await;
    let ada = h.user("ada@own.test").await;
    let pass = fake.resolver(&h.tokens).pass().await.unwrap();
    assert_eq!(pass.refused, 1, "{pass:?}");
    assert_eq!(row(&h.pool, ada).await, Some((false, false)));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let produced = fake.fake.produced.load(Ordering::SeqCst);
    assert!(produced < gravatar::MAX_RESPONSE_BYTES / 2, "{produced}");
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_body_that_trickles_past_the_timeout_is_a_transport_failure() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Trickle(Duration::from_millis(500), 7)).await;
    let ada = h.user("ada@own.test").await;
    let upstream = Upstream::local(fake.base.clone(), gravatar::REQUEST_TIMEOUT).unwrap();
    let resolver = GravatarResolver::new(h.tokens.clone(), upstream);
    let pass = resolver.pass().await.unwrap();
    assert_eq!(pass.failed, 1, "{pass:?}");
    let failure = pass.first_failure.unwrap();
    assert!(failure.starts_with("timed out"), "{failure}");
    assert!(!failure.contains(&hash_of("ada@own.test")), "{failure}");
    assert!(!failure.contains("/avatar/"), "{failure}");
    assert_eq!(row(&h.pool, ada).await, Some((false, true)));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn users_never_tried_come_before_users_waiting_for_a_retry() {
    let h = Harness::new(8).await;
    let fake = FakeGravatar::start(Answer::Status(StatusCode::SERVICE_UNAVAILABLE, &[])).await;
    for index in 0..gravatar::BATCH {
        h.user(&format!("user{index}@own.test")).await;
    }
    let resolver = fake.resolver(&h.tokens);
    assert_eq!(resolver.pass().await.unwrap().failed, gravatar::BATCH);
    let newcomer = h.user("zoe@own.test").await;
    advance(&h.clock, 11 * 60);
    assert_eq!(resolver.pass().await.unwrap().failed, gravatar::BATCH);
    assert_eq!(row(&h.pool, newcomer).await, Some((false, true)));
    h.finish().await;
}
