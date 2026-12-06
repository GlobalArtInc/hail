mod common;
mod manual_support;
mod provisioning_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hail_core::accounts::{AccountStatus, ENGINE_APPLY_TIMEOUT, ManualAccess};
use hail_core::provisioning::{AccountEngine, EngineFuture, Line, LineState, SipCredentials};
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
    rig.lab.stream_open(1).await;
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
