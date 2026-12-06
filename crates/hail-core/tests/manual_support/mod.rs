#![allow(dead_code, unused_imports)]

use std::sync::Arc;

use hail_core::accounts::{
    AccountEntry, AccountOrigin, AccountStatus, AccountsSnapshot, ManualAccess, ManualAccountInput,
    ManualAccounts, ManualConfig,
};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretStore};
use hail_core::provisioning::{AccountEngine, LineState};
use hail_core::{Core, CoreConfig};
use hail_proto::Secret;
use hail_proto::profile::{Srtp, Transport};

use crate::common::TempDir;
use crate::provisioning_support::{
    FakeEngine, GuardedStore, Lab, ManualTimer, RETRY_MAX, RETRY_MIN, eventually, lock,
};

pub const PASSWORD: &str = "manual-pw-7c21e5";

pub fn input(domain: &str) -> ManualAccountInput {
    ManualAccountInput {
        label: Some("Home".to_owned()),
        display_name: None,
        username: "ada".to_owned(),
        auth_user: Some("ada-auth".to_owned()),
        domain: domain.to_owned(),
        port: None,
        transport: Transport::Tls,
        srtp: Srtp::Optional,
        password: Some(Secret::new(PASSWORD)),
    }
}

pub fn manual_config(timer: &Arc<ManualTimer>) -> ManualConfig {
    ManualConfig {
        retry_min: RETRY_MIN,
        retry_max: RETRY_MAX,
        timer: timer.clone(),
    }
}

pub fn manual_keys(engine: &FakeEngine) -> Vec<String> {
    engine
        .keys()
        .into_iter()
        .filter(|key| key.starts_with("manual:"))
        .collect()
}

pub fn manual_entries(snapshot: &AccountsSnapshot) -> Vec<&AccountEntry> {
    snapshot
        .accounts
        .iter()
        .filter(|entry| entry.origin == AccountOrigin::Manual)
        .collect()
}

pub struct Solo {
    pub dir: TempDir,
    pub core: Option<Core>,
    pub engine: Arc<FakeEngine>,
    pub secrets: Arc<MemorySecretStore>,
    pub guard: Arc<GuardedStore>,
    pub timer: Arc<ManualTimer>,
    pub manual: Option<ManualAccounts>,
}

impl Solo {
    pub async fn start() -> Solo {
        let dir = TempDir::new();
        let core = Core::start(CoreConfig::new(dir.path())).unwrap();
        let engine = Arc::new(FakeEngine::new(Arc::default()));
        let secrets = Arc::new(MemorySecretStore::new());
        let guard = Arc::new(GuardedStore::new(secrets.clone()));
        let timer = Arc::new(ManualTimer::new());
        let manual =
            ManualAccounts::start(&core, engine.clone(), guard.clone(), manual_config(&timer))
                .await
                .unwrap();
        Solo {
            dir,
            core: Some(core),
            engine,
            secrets,
            guard,
            timer,
            manual: Some(manual),
        }
    }

    pub fn manual(&self) -> &ManualAccounts {
        self.manual.as_ref().unwrap()
    }

    pub fn core(&self) -> &Core {
        self.core.as_ref().unwrap()
    }

    pub async fn restart(&mut self) {
        if let Some(manual) = self.manual.take() {
            manual.shutdown().await;
        }
        if let Some(core) = self.core.take() {
            core.shutdown().await.unwrap();
        }
        lock(&self.engine.lines).clear();
        let core = Core::start(CoreConfig::new(self.dir.path())).unwrap();
        self.manual = Some(
            ManualAccounts::start(
                &core,
                self.engine.clone(),
                self.guard.clone(),
                manual_config(&self.timer),
            )
            .await
            .unwrap(),
        );
        self.core = Some(core);
    }

    pub fn password(&self, id: &str) -> Option<String> {
        self.secrets
            .load(&SecretKey::manual_password(id))
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    }

    pub fn sql(&self, statement: &str) {
        let conn = rusqlite::Connection::open(self.dir.path().join("hail.db")).unwrap();
        conn.execute_batch(statement).unwrap();
    }

    pub fn rows(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.dir.path().join("hail.db")).unwrap();
        conn.query_row("SELECT COUNT(*) FROM manual_account", [], |row| row.get(0))
            .unwrap()
    }

    pub fn database(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for name in ["hail.db", "hail.db-wal"] {
            if let Ok(content) = std::fs::read(self.dir.path().join(name)) {
                bytes.extend(content);
            }
        }
        bytes
    }
}

pub struct Rig {
    pub lab: Lab,
    pub manual: Option<ManualAccounts>,
    pub timer: Arc<ManualTimer>,
}

impl Rig {
    pub async fn start(profile: serde_json::Value, passwords: &[(&str, &str)]) -> Rig {
        let lab = Lab::start(profile, passwords).await;
        let mut rig = Rig {
            lab,
            manual: None,
            timer: Arc::new(ManualTimer::new()),
        };
        rig.attach(rig.lab.engine.clone()).await;
        rig
    }

    pub async fn attach(&mut self, engine: Arc<dyn AccountEngine>) {
        self.attach_with(engine, self.lab.store.clone()).await;
    }

    pub async fn attach_with(
        &mut self,
        engine: Arc<dyn AccountEngine>,
        secrets: Arc<dyn SecretStore>,
    ) {
        let manual =
            ManualAccounts::start(self.lab.core(), engine, secrets, manual_config(&self.timer))
                .await
                .unwrap();
        manual.follow(self.lab.provisioning()).await.unwrap();
        self.manual = Some(manual);
    }

    pub fn manual(&self) -> &ManualAccounts {
        self.manual.as_ref().unwrap()
    }

    pub async fn restart(&mut self) {
        if let Some(manual) = self.manual.take() {
            manual.shutdown().await;
        }
        self.lab.halt().await;
        lock(&self.lab.engine.lines).clear();
        self.lab.launch();
        self.attach(self.lab.engine.clone()).await;
    }

    pub async fn online(&self) {
        self.lab.stream_open(1).await;
        self.access("allow from the profile", ManualAccess::Allow)
            .await;
    }

    pub async fn access(&self, what: &str, wanted: ManualAccess) {
        eventually(what, || {
            (self.manual().snapshot().access == wanted).then_some(())
        })
        .await;
    }

    pub async fn keys(&self, wanted: &[String]) {
        let mut wanted = wanted.to_vec();
        wanted.sort();
        eventually("the engine lines", || {
            (self.lab.engine.keys() == wanted).then_some(())
        })
        .await;
    }
}
