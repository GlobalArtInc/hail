mod common;
mod server_support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::TestDb;
use common::secrets::{keyring, scope};
use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, BrowserOpenError, BrowserOpener, CallbackPages,
    ChallengeProgress, ManualClock, MemorySecretStore, RedirectMode, SecretKey, SecretStore,
    Session, SrvFuture, SrvLookup, Transport,
};
use hail_core::provisioning::{
    AccountEngine, EngineFuture, Line, LineState, Provisioning, ProvisioningConfig,
    ProvisioningStatus, SipCredentials,
};
use hail_core::{Core, CoreConfig};
use hail_proto::Secret;
use hail_proto::auth::ClientId;
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use hail_proto::profile::{CredentialMode, SipServer};
use hail_server::secrets::{PURPOSE_SIP_ACCOUNT, PgSecretStore, SecretStore as _};
use hail_server::store::assignments::{self, AssignmentTarget};
use hail_server::store::sip_accounts::{self, SipAccountFields};
use hail_server::store::{OrgScope, devices, sip_servers};
use serde_json::json;
use server_support::Server;
use sqlx::PgPool;
use url::Url;
use uuid::Uuid;

const DEV: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1")];
const ADMIN: &str = "admin";
const PBX_PASSWORD: &str = "pbx-line-6f0e2c";
const WAIT_LIMIT: Duration = Duration::from_secs(30);
const WIPE_LIMIT: Duration = Duration::from_secs(5);
const FALLBACK_POLL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Engine {
    lines: Mutex<BTreeMap<String, (String, String)>>,
}

impl AccountEngine for Engine {
    fn apply<'a>(
        &'a self,
        key: &'a str,
        _line: &'a Line,
        credentials: SipCredentials,
    ) -> EngineFuture<'a> {
        let entry = (
            credentials.auth_user,
            credentials.password.expose().to_owned(),
        );
        self.lines.lock().unwrap().insert(key.to_owned(), entry);
        Box::pin(async { Ok(()) })
    }

    fn remove<'a>(&'a self, key: &'a str) -> EngineFuture<'a> {
        self.lines.lock().unwrap().remove(key);
        Box::pin(async { Ok(()) })
    }
}

impl Engine {
    fn password(&self, key: &str) -> Option<String> {
        self.lines
            .lock()
            .unwrap()
            .get(key)
            .map(|line| line.1.clone())
    }
}

struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _url: &Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError(
            "the challenge flow opens no browser".to_owned(),
        ))
    }
}

struct NoSrv;

impl SrvLookup for NoSrv {
    fn lookup<'a>(&'a self, _name: &'a str) -> SrvFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct Lab {
    database: TestDb,
    server: Server,
    pool: PgPool,
    scope: OrgScope,
    store: Arc<MemorySecretStore>,
    session: Session,
    account: Uuid,
    dir: tempfile::TempDir,
}

async fn sign_in(port: u16, store: Arc<MemorySecretStore>) -> Session {
    let config = AuthConfig {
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
            success: "done".to_owned(),
            failure: "failed".to_owned(),
        },
        browser_timeout: Duration::from_secs(60),
        redirect: RedirectMode::Loopback,
    };
    let deps = AuthDeps {
        secrets: store,
        clock: Arc::new(ManualClock::new()),
        browser: Arc::new(NoBrowser),
        srv: Arc::new(NoSrv),
    };
    let client = AuthClient::new(config, deps).unwrap();
    let server = client
        .discover(&format!("http://127.0.0.1:{port}"))
        .await
        .unwrap();
    let mut signin = client.challenge(&server, "local").unwrap();
    let ChallengeProgress::Step(prompt) = signin.begin().await.unwrap() else {
        panic!("expected the first step");
    };
    let inputs = prompt
        .fields
        .iter()
        .map(|field| (field.name.clone(), Secret::new(ADMIN)))
        .collect();
    let ChallengeProgress::SignedIn(session) = signin.answer(inputs).await.unwrap() else {
        panic!("expected a session");
    };
    session
}

impl Lab {
    async fn start() -> Lab {
        let database = TestDb::create().await;
        let mut server = Server::spawn(&database.url, DEV);
        server.wait_until_ready().await;
        let store = Arc::new(MemorySecretStore::new());
        let session = sign_in(server.port, store.clone()).await;
        let pool = database.pool().await;
        let scope = scope(&pool).await;
        let device = Uuid::parse_str(session.device_id().unwrap()).unwrap();
        let user = devices::find(&pool, &scope, device)
            .await
            .unwrap()
            .unwrap()
            .user_id;
        let pbx: SipServer =
            serde_json::from_value(json!({"id": "-", "domain": "pbx.example"})).unwrap();
        let pbx = sip_servers::create(&pool, &scope, &pbx).await.unwrap().id;
        let fields = SipAccountFields {
            sip_server_id: pbx,
            aor: "sip:1001@pbx.example".to_owned(),
            auth_user: Some("1001".to_owned()),
            display_name: None,
            call_display: None,
            credential_mode: CredentialMode::Static,
            unique_user_per_registration: false,
        };
        let account = sip_accounts::create(&pool, &scope, &fields)
            .await
            .unwrap()
            .id;
        let secrets = PgSecretStore::new(pool.clone(), keyring(common::TEST_KEK, &[]));
        let reference = secrets
            .put(&scope, PURPOSE_SIP_ACCOUNT, PBX_PASSWORD.as_bytes())
            .await
            .unwrap()
            .to_string();
        sip_accounts::set_secret_ref(&pool, &scope, account, Some(&reference))
            .await
            .unwrap();
        assignments::assign(&pool, &scope, account, AssignmentTarget::User(user), 0)
            .await
            .unwrap();
        Lab {
            database,
            server,
            pool,
            scope,
            store,
            session,
            account,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn password(&self) -> Option<String> {
        let key = SecretKey::sip_password(self.session.issuer(), &self.account.to_string());
        self.store
            .load(&key)
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    }

    async fn deliveries(&self) -> i64 {
        sqlx::query_scalar(
            "select count(*) from audit_event where org_id = $1 and action = 'credentials_delivered'",
        )
        .bind(self.scope.org_id())
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn finish(self) {
        self.server.stop();
        self.pool.close().await;
        self.database.drop_database().await;
    }
}

async fn until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT_LIMIT;
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn provision(lab: &Lab, engine: &Arc<Engine>) -> (Core, Provisioning) {
    let core = Core::start(CoreConfig::new(lab.dir.path())).unwrap();
    let provisioning = Provisioning::start(
        &core,
        lab.session.clone(),
        engine.clone(),
        ProvisioningConfig {
            fallback_poll_interval: FALLBACK_POLL,
            ..ProvisioningConfig::default()
        },
    )
    .unwrap();
    let key = lab.account.to_string();
    until("the provisioned line", || {
        engine.password(&key).as_deref() == Some(PBX_PASSWORD)
            && provisioning
                .snapshot()
                .accounts
                .first()
                .map(|line| &line.state)
                == Some(&LineState::Active)
    })
    .await;
    (core, provisioning)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_revoked_device_loses_its_line_and_password_within_five_seconds() {
    let lab = Lab::start().await;
    let engine = Arc::new(Engine::default());
    let (core, provisioning) = provision(&lab, &engine).await;
    assert_eq!(lab.password().as_deref(), Some(PBX_PASSWORD));
    let delivered = lab.deliveries().await;
    assert_eq!(delivered, 1);

    let snapshot = provisioning.sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Online);
    assert_eq!(lab.deliveries().await, delivered);

    let device = Uuid::parse_str(lab.session.device_id().unwrap()).unwrap();
    let since = Instant::now();
    devices::revoke(&lab.pool, &lab.scope, device)
        .await
        .unwrap();
    until("the wipe", || {
        matches!(
            provisioning.snapshot().status,
            ProvisioningStatus::Revoked { .. }
        )
    })
    .await;
    assert!(since.elapsed() < WIPE_LIMIT, "{:?}", since.elapsed());
    assert_eq!(
        provisioning.snapshot().status,
        ProvisioningStatus::Revoked { complete: true }
    );
    assert!(engine.lines.lock().unwrap().is_empty());
    assert_eq!(lab.password(), None);

    provisioning.shutdown().await;
    core.shutdown().await.unwrap();
    lab.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_stopped_server_leaves_the_line_registered_with_its_password() {
    let mut lab = Lab::start().await;
    let engine = Arc::new(Engine::default());
    let (core, provisioning) = provision(&lab, &engine).await;
    lab.server.terminate();
    lab.server.wait_for_exit().await;

    let snapshot = provisioning.sync_now().await.unwrap();
    assert_eq!(snapshot.status, ProvisioningStatus::Offline);
    assert_eq!(
        engine.password(&lab.account.to_string()).as_deref(),
        Some(PBX_PASSWORD)
    );
    assert_eq!(lab.password().as_deref(), Some(PBX_PASSWORD));

    provisioning.shutdown().await;
    core.shutdown().await.unwrap();
    lab.finish().await;
}
