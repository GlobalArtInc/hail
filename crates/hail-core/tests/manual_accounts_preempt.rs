mod common;
mod manual_support;
mod provisioning_support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use hail_core::accounts::{AccountStatus, ENGINE_APPLY_TIMEOUT, ManualAccess, ManualError};
use hail_core::auth::{MemorySecretStore, SecretKey, SecretStore, SecretStoreError};
use hail_core::provisioning::{AccountEngine, EngineFuture, Line, LineState, SipCredentials};
use hail_proto::Secret;
use manual_support::{Rig, input, manual_entries, manual_keys};
use provisioning_support::{FakeEngine, Push, account, eventually, lock, profile};
use serde_json::json;

const LIMIT: Duration = Duration::from_secs(10);

struct Hanging {
    inner: Arc<FakeEngine>,
    entered: AtomicBool,
}

impl AccountEngine for Hanging {
    fn apply<'a>(
        &'a self,
        key: &'a str,
        line: &'a Line,
        credentials: SipCredentials,
    ) -> EngineFuture<'a> {
        if key.starts_with("manual:") {
            self.entered.store(true, Ordering::SeqCst);
            return Box::pin(std::future::pending());
        }
        self.inner.apply(key, line, credentials)
    }

    fn remove<'a>(&'a self, key: &'a str) -> EngineFuture<'a> {
        self.inner.remove(key)
    }
}

async fn hanging_rig() -> (Rig, Arc<Hanging>) {
    let mut rig = Rig::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", "pbx-first-4c1d97")],
    )
    .await;
    rig.online().await;
    if let Some(manual) = rig.manual.take() {
        manual.shutdown().await;
    }
    let engine = Arc::new(Hanging {
        inner: rig.lab.engine.clone(),
        entered: AtomicBool::new(false),
    });
    rig.attach(engine.clone()).await;
    (rig, engine)
}

async fn entered(engine: &Hanging) {
    eventually("the engine to start applying", || {
        engine.entered.load(Ordering::SeqCst).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deny_does_not_wait_for_an_engine_that_is_still_registering_a_manual_line() {
    let (rig, engine) = hanging_rig().await;
    let creating = rig.manual().create(input("sip.example"));
    let denying = async {
        entered(&engine).await;
        let mut denied = profile(vec![account("first", "pbx.example")]);
        denied["policy"]["manual_accounts"] = json!("deny");
        *lock(&rig.lab.server.fake.profile) = denied;
        rig.lab.server.push(Push::Event(json!({
            "id": "e-1",
            "type": "profile_changed",
            "time": "2026-12-05T10:00:00Z"
        })));
    };
    let (created, ()) = tokio::time::timeout(LIMIT, async { tokio::join!(creating, denying) })
        .await
        .expect("the create call waited for the engine");
    let id = created.unwrap();

    rig.access("deny", ManualAccess::Deny).await;
    rig.manual().sync_now().await.unwrap();
    assert!(manual_keys(&rig.lab.engine).is_empty());
    assert!(rig.lab.log().contains(&format!("remove manual:{id}")));
    assert_eq!(
        manual_entries(&rig.manual().snapshot())[0].status,
        AccountStatus::DisabledByPolicy
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_that_never_answers_marks_the_line_failed_after_the_apply_timeout() {
    let (rig, engine) = hanging_rig().await;
    let creating = rig.manual().create(input("sip.example"));
    let waiting = async {
        entered(&engine).await;
        rig.timer
            .advance(ENGINE_APPLY_TIMEOUT + Duration::from_secs(1));
    };
    let (created, ()) = tokio::time::timeout(LIMIT, async { tokio::join!(creating, waiting) })
        .await
        .expect("the create call waited for the engine");
    created.unwrap();
    let status = manual_entries(&rig.manual().snapshot())[0].status.clone();
    assert!(
        matches!(&status, AccountStatus::Line(LineState::Failed(text)) if text.contains("in time")),
        "{status:?}"
    );
}

struct SlowStore {
    inner: Arc<MemorySecretStore>,
    armed: AtomicBool,
    entered: AtomicBool,
    released: Mutex<bool>,
    wake: Condvar,
}

impl SlowStore {
    fn release(&self) {
        *lock(&self.released) = true;
        self.wake.notify_all();
    }
}

impl SecretStore for SlowStore {
    fn load(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        if self.armed.load(Ordering::SeqCst) {
            self.entered.store(true, Ordering::SeqCst);
            let mut released = lock(&self.released);
            while !*released {
                released = self
                    .wake
                    .wait(released)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
        self.inner.load(key)
    }

    fn save(&self, key: &SecretKey, value: &Secret) -> Result<(), SecretStoreError> {
        self.inner.save(key, value)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        self.inner.delete(key)
    }
}

struct Release(Arc<SlowStore>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}

async fn slow_store_rig() -> (Rig, Arc<SlowStore>, Release, String) {
    let mut rig = Rig::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", "pbx-first-4c1d97")],
    )
    .await;
    rig.online().await;
    if let Some(manual) = rig.manual.take() {
        manual.shutdown().await;
    }
    let store = Arc::new(SlowStore {
        inner: rig.lab.store.clone(),
        armed: AtomicBool::new(false),
        entered: AtomicBool::new(false),
        released: Mutex::new(false),
        wake: Condvar::new(),
    });
    let release = Release(store.clone());
    rig.attach_with(rig.lab.engine.clone(), store.clone()).await;
    let running = rig.manual().create(input("sip.example")).await.unwrap();
    rig.keys(&["first".to_owned(), format!("manual:{running}")])
        .await;
    (rig, store, release, running)
}

async fn store_entered(store: &SlowStore) {
    eventually("the store to start reading", || {
        store.entered.load(Ordering::SeqCst).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deny_does_not_wait_for_a_secret_store_that_is_still_reading_a_password() {
    let (rig, store, _release, running) = slow_store_rig().await;
    store.armed.store(true, Ordering::SeqCst);
    let creating = rig.manual().create(input("sip.example"));
    let denying = async {
        store_entered(&store).await;
        let mut denied = profile(vec![account("first", "pbx.example")]);
        denied["policy"]["manual_accounts"] = json!("deny");
        *lock(&rig.lab.server.fake.profile) = denied;
        rig.lab.server.push(Push::Event(json!({
            "id": "e-1",
            "type": "profile_changed",
            "time": "2026-12-05T10:00:00Z"
        })));
    };
    let (created, ()) = tokio::time::timeout(LIMIT, async { tokio::join!(creating, denying) })
        .await
        .expect("the create call waited for the secret store");
    created.unwrap();
    rig.keys(&["first".to_owned()]).await;
    assert!(rig.lab.log().contains(&format!("remove manual:{running}")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_create_or_update_queued_behind_a_switch_to_view_only_is_refused() {
    let (rig, store, _release, running) = slow_store_rig().await;
    store.armed.store(true, Ordering::SeqCst);
    let busy = rig.manual().create(input("sip.example"));
    let mut renamed = input("sip.example");
    renamed.username = "grace".to_owned();
    let updating = rig.manual().update(&running, renamed);
    let queued = rig.manual().create(input("sip.example"));
    let switching = async {
        store_entered(&store).await;
        store.armed.store(false, Ordering::SeqCst);
        let mut view_only = profile(vec![account("first", "pbx.example")]);
        view_only["policy"]["manual_accounts"] = json!("view_only");
        *lock(&rig.lab.server.fake.profile) = view_only;
        rig.lab.server.push(Push::Event(json!({
            "id": "e-1",
            "type": "profile_changed",
            "time": "2026-12-05T10:00:00Z"
        })));
    };
    let (busy, updated, queued, ()) = tokio::time::timeout(LIMIT, async {
        tokio::join!(busy, updating, queued, switching)
    })
    .await
    .expect("the queued requests waited for the secret store");
    let id = busy.unwrap();
    assert_eq!(updated, Err(ManualError::Forbidden));
    assert_eq!(queued, Err(ManualError::Forbidden));
    let snapshot = rig.manual().snapshot();
    assert_eq!(snapshot.access, ManualAccess::ViewOnly);
    let listed = manual_entries(&snapshot);
    assert_eq!(
        listed
            .iter()
            .map(|entry| entry.id.clone().unwrap())
            .collect::<Vec<_>>(),
        vec![running, id]
    );
    assert!(
        listed
            .iter()
            .all(|entry| entry.manual.as_ref().unwrap().username == "ada")
    );
}
