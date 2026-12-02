#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use axum::Router;
use hail_proto::Secret;
use hail_proto::auth::{ChallengeRequest, ClientId, FormBody};
use hail_server::discovery::PluginRegistry;
use hail_server::http::{self, PeerAddr};
use hail_server::oauth::OAuthState;
use hail_server::passwords::{
    self, HashCall, HashHook, HashSettings, PasswordError, PasswordHasher, PasswordReset, Reset,
};
use hail_server::secrets::SecretStore;
use hail_server::signin::{LockoutPolicy, NetworkGroup, SigninService, SigninSettings};
use hail_server::store::refresh_families::TokenHash;
use hail_server::store::signin_failures::{self, FailureState};
use hail_server::store::{self, OrgScope, auth_methods, users};
use hail_server::tokens::codes::s256_challenge;
use hail_server::tokens::{ManualClock, TokenService};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::common::TestDb;
use crate::tokens_support::{self, DESKTOP_CLIENT, Reply, form_request, send, settings, verifier};

pub const PASSWORD: &str = "correct horse battery staple";
pub const METHOD: &str = "local";
pub const CHALLENGE_PATH: &str = "/oauth/challenge";

pub const FAST_HASH: HashSettings = HashSettings {
    memory_kib: 256,
    iterations: 1,
    parallelism: 1,
    concurrency: 4,
    queue: 64,
    max_password_bytes: 1024,
};

#[derive(Clone)]
pub struct Options {
    pub hash: HashSettings,
    pub settings: SigninSettings,
    pub challenge_failures: u32,
    pub connections: u32,
    pub hook: Option<HashHook>,
}

pub struct Gate {
    pub armed: AtomicBool,
    pub entered: Barrier,
    pub release: Barrier,
}

pub fn gate() -> (Arc<Gate>, HashHook) {
    let gate = Arc::new(Gate {
        armed: AtomicBool::new(false),
        entered: Barrier::new(2),
        release: Barrier::new(2),
    });
    let held = gate.clone();
    let hook: HashHook = Arc::new(move |_| {
        if held.armed.swap(false, Ordering::SeqCst) {
            held.entered.wait();
            held.release.wait();
        }
    });
    (gate, hook)
}

pub async fn wait(gate: &Arc<Gate>, pick: fn(&Gate) -> &Barrier) {
    let gate = gate.clone();
    tokio::task::spawn_blocking(move || {
        pick(&gate).wait();
    })
    .await
    .unwrap();
}

pub fn recorder() -> (Arc<Mutex<Vec<HashCall>>>, HashHook) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let hook: HashHook = Arc::new(move |call| recorded.lock().unwrap().push(call));
    (calls, hook)
}

impl Default for Options {
    fn default() -> Options {
        Options {
            hash: FAST_HASH,
            settings: SigninSettings {
                policy: Default::default(),
                lockout: LockoutPolicy::default(),
            },
            challenge_failures: 10_000,
            connections: 8,
            hook: None,
        }
    }
}

pub struct Started {
    pub reply: Reply,
    pub session: String,
    pub verifier: String,
}

pub struct SigninHarness {
    pub database: TestDb,
    pub pool: PgPool,
    pub scope: OrgScope,
    pub clock: Arc<ManualClock>,
    pub tokens: TokenService,
    pub signin: SigninService,
    pub secrets: Arc<dyn SecretStore>,
    pub router: Router,
}

pub async fn fail(harness: &SigninHarness, username: &str, times: usize, peer: &str) {
    let mut started = harness.start_from(peer).await;
    let mut used = 0;
    for _ in 0..times {
        if used == 4 {
            started = harness.start_from(peer).await;
            used = 0;
        }
        let reply = harness
            .credentials_from(&started.session, username, "wrong guess", peer)
            .await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
        used += 1;
    }
}

pub fn first_form(client: &str, verifier: &str, device: Option<&str>) -> String {
    ChallengeRequest::first(
        ClientId::from(client),
        METHOD,
        s256_challenge(verifier),
        device.map(str::to_owned),
        BTreeMap::new(),
    )
    .unwrap()
    .to_form()
    .unwrap()
}

pub fn next_form(client: &str, session: &str, inputs: &[(&str, &str)]) -> String {
    let inputs = inputs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Secret::new(*value)))
        .collect();
    ChallengeRequest::subsequent(ClientId::from(client), METHOD, Secret::new(session), inputs)
        .unwrap()
        .to_form()
        .unwrap()
}

pub fn without_session(body: &Value) -> Value {
    let mut body = body.clone();
    if let Some(object) = body.as_object_mut() {
        object.remove("auth_session");
    }
    body
}

pub fn assert_step(reply: &Reply, step: &str, error: Option<&str>) {
    assert_eq!(
        reply.status,
        axum::http::StatusCode::OK,
        "{}",
        reply.summary()
    );
    assert_eq!(reply.body["status"], "step", "{}", reply.summary());
    assert_eq!(reply.body["step"], step, "{}", reply.summary());
    match error {
        Some(code) => assert_eq!(reply.body["error"]["code"], code, "{}", reply.summary()),
        None => assert!(reply.body.get("error").is_none(), "{}", reply.summary()),
    }
    tokens_support::assert_not_cached(reply);
}

pub fn assert_oauth_error(reply: &Reply, status: u16, error: &str) {
    assert_eq!(reply.status.as_u16(), status, "{}", reply.summary());
    assert_eq!(reply.body["error"], error, "{}", reply.summary());
    tokens_support::assert_not_cached(reply);
}

pub fn code_of(reply: &Reply) -> Secret {
    assert_eq!(
        reply.status,
        axum::http::StatusCode::OK,
        "{}",
        reply.summary()
    );
    assert_eq!(reply.body["status"], "code", "{}", reply.summary());
    Secret::new(reply.body["authorization_code"].as_str().unwrap())
}

impl SigninHarness {
    pub async fn new() -> SigninHarness {
        SigninHarness::with(Options::default()).await
    }

    pub async fn with(options: Options) -> SigninHarness {
        let (database, setup) = TestDb::migrated().await;
        setup.close().await;
        let pool = database.wide_pool(options.connections).await;
        let scope = store::ensure_single_organisation(&pool, "Own", "own")
            .await
            .unwrap();
        auth_methods::ensure_default_password_method(&pool, &scope)
            .await
            .unwrap();
        let clock = Arc::new(ManualClock::starting_now());
        let secrets = tokens_support::secret_store(&pool);
        let tokens =
            TokenService::new(pool.clone(), settings(), clock.clone(), secrets.clone()).unwrap();
        let hasher = PasswordHasher::observed(&options.hash, options.hook.clone()).unwrap();
        let signin = SigninService::new(
            tokens.clone(),
            Arc::new(PluginRegistry::stage_one()),
            hasher,
            secrets.clone(),
            options.settings,
        )
        .unwrap();
        signin.prepare().await.unwrap();
        let oauth = OAuthState::new(tokens.clone(), tokens_support::limits(10_000, 100_000))
            .with_signin(signin.clone(), options.challenge_failures);
        let router = http::app_router(tokens_support::app_state(pool.clone()), oauth, true);
        SigninHarness {
            database,
            pool,
            scope,
            clock,
            tokens,
            signin,
            secrets,
            router,
        }
    }

    pub async fn name_key(&self, username: &str) -> TokenHash {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        key.name(&self.scope, username)
    }

    pub async fn network_key(&self, username: &str, peer: Option<&str>) -> TokenHash {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        let address = peer.map(|peer| peer.parse::<SocketAddr>().unwrap().ip());
        key.network(&self.scope, username, &NetworkGroup::of(address))
    }

    pub async fn reset(&self, reset: Reset<'_>) -> Result<PasswordReset, PasswordError> {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        passwords::reset_password(&self.pool, &self.scope, self.signin.hasher(), &key, reset).await
    }

    pub async fn known_since(&self, username: &str, peer: &str) -> Option<OffsetDateTime> {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        let address = peer.parse::<SocketAddr>().unwrap().ip();
        let known = key
            .known_network(&self.scope, username, &NetworkGroup::of(Some(address)))
            .unwrap();
        sqlx::query_scalar("select last_success_at from known_network where network_key = $1")
            .bind(known.as_slice())
            .fetch_optional(&self.pool)
            .await
            .unwrap()
    }

    pub async fn failures(&self, key: &TokenHash) -> Option<FailureState> {
        signin_failures::state(&self.pool, &self.scope, key)
            .await
            .unwrap()
    }

    pub async fn user(&self, email: &str, password: Option<&str>, must_change: bool) -> Uuid {
        let user = users::create(
            &self.pool,
            &self.scope,
            &users::NewUser {
                email: email.to_owned(),
                display_name: None,
                attributes: json!({}),
                must_change_password: false,
                dev_seeded: false,
            },
        )
        .await
        .unwrap();
        if let Some(password) = password {
            passwords::set_password(
                &self.pool,
                &self.scope,
                self.signin.hasher(),
                user.id,
                &Secret::new(password),
                must_change,
            )
            .await
            .unwrap();
        }
        user.id
    }

    pub async fn post(&self, form: &str, client: Option<&str>) -> Reply {
        send(&self.router, form_request(CHALLENGE_PATH, form, client)).await
    }

    pub async fn post_from(&self, form: &str, peer: &str) -> Reply {
        let mut request = form_request(CHALLENGE_PATH, form, Some(DESKTOP_CLIENT));
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(PeerAddr(peer));
        send(&self.router, request).await
    }

    pub async fn start_from(&self, peer: &str) -> Started {
        let verifier = verifier();
        let reply = self
            .post_from(&first_form("hail-desktop", &verifier, None), peer)
            .await;
        assert_step(&reply, "credentials", None);
        let session = reply.body["auth_session"].as_str().unwrap().to_owned();
        Started {
            reply,
            session,
            verifier,
        }
    }

    pub async fn credentials_from(
        &self,
        session: &str,
        username: &str,
        password: &str,
        peer: &str,
    ) -> Reply {
        let form = next_form(
            "hail-desktop",
            session,
            &[("username", username), ("password", password)],
        );
        self.post_from(&form, peer).await
    }

    pub async fn attempt_from(&self, username: &str, password: &str, peer: &str) -> Reply {
        let started = self.start_from(peer).await;
        self.credentials_from(&started.session, username, password, peer)
            .await
    }

    pub async fn start(&self) -> Started {
        self.start_with("hail-desktop", None).await
    }

    pub async fn start_with(&self, client: &str, device: Option<&str>) -> Started {
        let verifier = verifier();
        let reply = self
            .post(&first_form(client, &verifier, device), Some(DESKTOP_CLIENT))
            .await;
        assert_step(&reply, "credentials", None);
        let session = reply.body["auth_session"].as_str().unwrap().to_owned();
        Started {
            reply,
            session,
            verifier,
        }
    }

    pub async fn submit(&self, session: &str, inputs: &[(&str, &str)]) -> Reply {
        self.post(
            &next_form("hail-desktop", session, inputs),
            Some(DESKTOP_CLIENT),
        )
        .await
    }

    pub async fn credentials(&self, session: &str, username: &str, password: &str) -> Reply {
        self.submit(session, &[("username", username), ("password", password)])
            .await
    }

    pub async fn attempt(&self, username: &str, password: &str) -> Reply {
        let started = self.start().await;
        self.credentials(&started.session, username, password).await
    }

    pub async fn exchange(&self, code: &Secret, verifier: &str) -> Reply {
        send(
            &self.router,
            form_request(
                "/oauth/token",
                &tokens_support::code_form("hail-desktop", code, verifier, None),
                Some(DESKTOP_CLIENT),
            ),
        )
        .await
    }

    pub async fn sign_in(&self, username: &str, password: &str) -> tokens_support::Issued {
        let started = self.start().await;
        let reply = self.credentials(&started.session, username, password).await;
        let exchanged = self.exchange(&code_of(&reply), &started.verifier).await;
        assert_eq!(
            exchanged.status,
            axum::http::StatusCode::OK,
            "{}",
            exchanged.summary()
        );
        tokens_support::issued(&exchanged)
    }

    pub async fn device(&self, access: &str) -> Reply {
        send(
            &self.router,
            tokens_support::api_request("GET", access, Some(DESKTOP_CLIENT), None),
        )
        .await
    }

    pub async fn refresh(&self, refresh: &str) -> Reply {
        send(
            &self.router,
            form_request(
                "/oauth/token",
                &tokens_support::refresh_form("hail-desktop", refresh),
                Some(DESKTOP_CLIENT),
            ),
        )
        .await
    }

    pub async fn audit(&self, action: &str) -> Vec<Value> {
        sqlx::query_scalar("select details from audit_event where action = $1 order by at, id")
            .bind(action)
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    pub async fn audit_text(&self) -> String {
        let rows: Vec<String> = sqlx::query_scalar(
            "select actor || ' ' || action || ' ' || coalesce(target, '') || ' ' || details::text \
             from audit_event order by at, id",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();
        rows.join("\n")
    }

    pub async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    pub async fn stored_hash(&self, user_id: Uuid) -> String {
        sqlx::query_scalar("select hash from user_password where user_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn finish(self) {
        drop(self.router);
        drop(self.signin);
        drop(self.tokens);
        self.pool.close().await;
        self.database.drop_database().await;
    }
}
