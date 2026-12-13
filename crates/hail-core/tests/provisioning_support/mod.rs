#![allow(dead_code, unused_imports)]

mod engine;
mod server;
mod store;

pub use engine::{FakeEngine, ManualTimer};
pub use server::{FakeServer, Push, Scripted};
pub use store::GuardedStore;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, BrowserOpenError, BrowserOpener, CallbackPages, ManualClock,
    MemorySecretStore, RedirectMode, SecretKey, SecretKind, SecretStore, Server, Session,
    SrvFuture, SrvLookup, Transport,
};
use hail_core::provisioning::{
    Provisioning, ProvisioningConfig, ProvisioningSnapshot, ProvisioningStatus,
};
use hail_core::{Core, CoreConfig};
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use serde_json::{Value, json};
use url::Url;

use crate::common::TempDir;

pub const WAIT_LIMIT: Duration = Duration::from_secs(20);
pub const POLL: Duration = Duration::from_secs(3600);
pub const FALLBACK_POLL: Duration = Duration::from_secs(600);
pub const RETRY_MIN: Duration = Duration::from_secs(1);
pub const RETRY_MAX: Duration = Duration::from_secs(8);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn account(id: &str, domain: &str) -> Value {
    json!({
        "id": id,
        "aor": format!("sip:{id}@{domain}"),
        "credential_mode": "static",
        "sip_server": { "id": "pbx", "domain": domain, "label": "PBX" }
    })
}

pub fn profile(accounts: Vec<Value>) -> Value {
    json!({
        "schema_version": 1,
        "organisation": { "name": "Example" },
        "policy": { "offline_grace_days": 7 },
        "accounts": accounts
    })
}

pub async fn eventually<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + WAIT_LIMIT;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _url: &Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError("no browser in tests".to_owned()))
    }
}

struct NoSrv;

impl SrvLookup for NoSrv {
    fn lookup<'a>(&'a self, _name: &'a str) -> SrvFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn auth_config() -> AuthConfig {
    AuthConfig {
        client_id: ClientId::Desktop,
        client_info: ClientInfo {
            app: "hail-desktop".to_owned(),
            version: "1.0.0".to_owned(),
            core: "1.0.0".to_owned(),
            platform: Platform::Macos,
            caps: Vec::new(),
        },
        transport: Transport::TlsOrLoopbackHttp,
        callback_pages: CallbackPages {
            success: "signed in".to_owned(),
            failure: "failed".to_owned(),
        },
        browser_timeout: Duration::from_secs(10),
        redirect: RedirectMode::Loopback,
    }
}

pub struct Lab {
    pub dir: TempDir,
    pub server: FakeServer,
    pub store: Arc<MemorySecretStore>,
    pub guard: Arc<GuardedStore>,
    pub clock: Arc<ManualClock>,
    pub timer: Arc<ManualTimer>,
    pub engine: Arc<FakeEngine>,
    pub session: Session,
    idle_timeout: Duration,
    client: AuthClient,
    discovered: Server,
    core: Option<Core>,
    provisioning: Option<Provisioning>,
}

impl Lab {
    pub async fn start(profile: Value, passwords: &[(&str, &str)]) -> Lab {
        Lab::start_idle(
            profile,
            passwords,
            ProvisioningConfig::DEFAULT_STREAM_IDLE_TIMEOUT,
        )
        .await
    }

    pub async fn start_with(
        profile: Value,
        passwords: &[(&str, &str)],
        prepare: impl FnOnce(&FakeServer),
    ) -> Lab {
        Lab::start_prepared(
            profile,
            passwords,
            ProvisioningConfig::DEFAULT_STREAM_IDLE_TIMEOUT,
            prepare,
        )
        .await
    }

    pub async fn start_idle(
        profile: Value,
        passwords: &[(&str, &str)],
        idle_timeout: Duration,
    ) -> Lab {
        Lab::start_prepared(profile, passwords, idle_timeout, |_| {}).await
    }

    async fn start_prepared(
        profile: Value,
        passwords: &[(&str, &str)],
        idle_timeout: Duration,
        prepare: impl FnOnce(&FakeServer),
    ) -> Lab {
        let server = FakeServer::start(profile, passwords).await;
        prepare(&server);
        let store = Arc::new(MemorySecretStore::new());
        let guard = Arc::new(GuardedStore::new(store.clone()));
        let clock = Arc::new(ManualClock::new());
        let deps = AuthDeps {
            secrets: guard.clone(),
            clock: clock.clone(),
            browser: Arc::new(NoBrowser),
            srv: Arc::new(NoSrv),
        };
        let client = AuthClient::new(auth_config(), deps).unwrap();
        let discovered = client.discover(&server.url()).await.unwrap();
        let refresh = SecretKey::new(SecretKind::RefreshToken, discovered.issuer());
        store.save(&refresh, &Secret::new("refresh-0")).unwrap();
        let session = client.restore(&discovered).await.unwrap().unwrap();
        let engine = Arc::new(FakeEngine::new(Arc::clone(&server.fake.log)));
        let mut lab = Lab {
            dir: TempDir::new(),
            server,
            store,
            guard,
            clock,
            timer: Arc::new(ManualTimer::new()),
            engine,
            session,
            idle_timeout,
            client,
            discovered,
            core: None,
            provisioning: None,
        };
        lab.launch();
        lab
    }

    pub fn config(&self) -> ProvisioningConfig {
        ProvisioningConfig {
            poll_interval: POLL,
            fallback_poll_interval: FALLBACK_POLL,
            retry_min: RETRY_MIN,
            retry_max: RETRY_MAX,
            stream_idle_timeout: self.idle_timeout,
            timer: self.timer.clone(),
            ..ProvisioningConfig::default()
        }
    }

    pub fn launch(&mut self) {
        let core = Core::start(CoreConfig::new(self.dir.path())).unwrap();
        let provisioning = Provisioning::start(
            &core,
            self.session.clone(),
            self.engine.clone(),
            self.config(),
        )
        .unwrap();
        self.core = Some(core);
        self.provisioning = Some(provisioning);
    }

    pub async fn sign_in_again(&mut self) {
        let refresh = SecretKey::new(SecretKind::RefreshToken, self.discovered.issuer());
        self.store
            .save(&refresh, &Secret::new("refresh-again"))
            .unwrap();
        self.session = self
            .client
            .restore(&self.discovered)
            .await
            .unwrap()
            .unwrap();
        let provisioning = Provisioning::start(
            self.core.as_ref().unwrap(),
            self.session.clone(),
            self.engine.clone(),
            self.config(),
        )
        .unwrap();
        self.provisioning = Some(provisioning);
    }

    pub async fn halt(&mut self) {
        if let Some(provisioning) = self.provisioning.take() {
            provisioning.shutdown().await;
        }
        if let Some(core) = self.core.take() {
            core.shutdown().await.unwrap();
        }
    }

    pub fn core(&self) -> &Core {
        self.core.as_ref().unwrap()
    }

    pub fn provisioning(&self) -> &Provisioning {
        self.provisioning.as_ref().unwrap()
    }

    pub fn take(&mut self) -> Provisioning {
        self.provisioning.take().unwrap()
    }

    pub fn snapshot(&self) -> ProvisioningSnapshot {
        self.provisioning().snapshot()
    }

    pub async fn settled(&self, what: &str, check: impl Fn(&ProvisioningSnapshot) -> bool) {
        eventually(what, || check(&self.snapshot()).then_some(())).await;
    }

    pub async fn active(&self, keys: &[&str]) {
        let wanted: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
        eventually("the engine lines", || {
            (self.engine.keys() == wanted).then_some(())
        })
        .await;
    }

    pub async fn stream_open(&self, count: usize) {
        eventually("an event stream", || {
            (lock(&self.server.fake.stream_tokens).len() >= count
                && self.snapshot().events_connected)
                .then_some(())
        })
        .await;
    }

    pub fn password(&self, id: &str) -> Option<String> {
        self.store
            .load(&SecretKey::sip_password(self.session.issuer(), id))
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    }

    pub fn log(&self) -> Vec<String> {
        lock(&self.server.fake.log).clone()
    }

    pub fn database(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for name in ["hail.db", "hail.db-wal", "hail.db-shm"] {
            if let Ok(content) = std::fs::read(self.dir.path().join(name)) {
                bytes.extend(content);
            }
        }
        bytes
    }

    pub fn cached_rows(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.dir.path().join("hail.db")).unwrap();
        conn.query_row(
            "SELECT (SELECT COUNT(*) FROM provisioning_profile) + \
             (SELECT COUNT(*) FROM provisioning_credential)",
            [],
            |row| row.get(0),
        )
        .unwrap()
    }

    pub fn status(&self) -> ProvisioningStatus {
        self.snapshot().status
    }
}

pub fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}
