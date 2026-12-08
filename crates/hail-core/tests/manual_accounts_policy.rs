mod common;
mod manual_support;
mod provisioning_support;

use hail_core::accounts::{AccountOrigin, AccountStatus, ManualAccess, ManualError};
use hail_core::auth::{SecretKey, SecretStore};
use hail_core::provisioning::{LineState, ProvisioningStatus};
use manual_support::{PASSWORD, Rig, input, manual_entries, manual_keys};
use provisioning_support::{Push, account, lock, profile};
use serde_json::{Value, json};

const FIRST: &str = "pbx-first-4c1d97";

fn with_policy(mut base: Value, policy: Value) -> Value {
    for (key, value) in policy.as_object().unwrap() {
        base["policy"][key] = value.clone();
    }
    base
}

fn denying() -> Value {
    with_policy(
        profile(vec![account("first", "pbx.example")]),
        json!({"manual_accounts": "deny"}),
    )
}

fn allowing() -> Value {
    profile(vec![account("first", "pbx.example")])
}

fn view_only() -> Value {
    with_policy(allowing(), json!({"manual_accounts": "view_only"}))
}

async fn change_profile(rig: &Rig, next: Value) {
    *lock(&rig.lab.server.fake.profile) = next;
    rig.lab.server.push(Push::Event(json!({
        "id": format!("e-{}", rig.lab.log().len()),
        "type": "profile_changed",
        "time": "2026-12-05T10:00:00Z"
    })));
}

fn keys(id: &str) -> Vec<String> {
    vec!["first".to_owned(), format!("manual:{id}")]
}

async fn switched_to_view_only() -> (Rig, String) {
    let rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let id = rig.manual().create(input("sip.example")).await.unwrap();
    rig.keys(&keys(&id)).await;
    change_profile(&rig, view_only()).await;
    rig.access("view_only", ManualAccess::ViewOnly).await;
    rig.manual().sync_now().await.unwrap();
    (rig, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_only_keeps_existing_manual_accounts_listed_and_registered() {
    let (rig, id) = switched_to_view_only().await;
    rig.keys(&keys(&id)).await;
    assert!(
        !rig.lab
            .log()
            .iter()
            .any(|line| line == &format!("remove manual:{id}"))
    );
    let snapshot = rig.manual().snapshot();
    assert_eq!(snapshot.access, ManualAccess::ViewOnly);
    let listed = manual_entries(&snapshot)[0];
    assert!(listed.visible());
    assert_eq!(listed.status, AccountStatus::Line(LineState::Active));
    assert_eq!(listed.manual.as_ref().unwrap().domain, "sip.example");
    assert_eq!(
        snapshot.accounts[0].status,
        AccountStatus::Line(LineState::Active)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_only_refuses_to_add_or_edit_a_manual_account() {
    let (rig, id) = switched_to_view_only().await;
    assert_eq!(
        rig.manual().create(input("sip.example")).await,
        Err(ManualError::Forbidden)
    );
    let mut renamed = input("sip.example");
    renamed.username = "grace".to_owned();
    assert_eq!(
        rig.manual().update(&id, renamed).await,
        Err(ManualError::Forbidden)
    );
    assert_eq!(manual_entries(&rig.manual().snapshot()).len(), 1);
    assert_eq!(
        lock(&rig.lab.engine.lines)[&format!("manual:{id}")]
            .line
            .account
            .aor,
        "sip:ada@sip.example"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_only_lets_the_user_remove_a_manual_account() {
    let (rig, id) = switched_to_view_only().await;
    rig.manual().delete(&id).await.unwrap();
    rig.keys(&["first".to_owned()]).await;
    assert!(manual_entries(&rig.manual().snapshot()).is_empty());
    assert_eq!(
        rig.lab
            .store
            .load(&SecretKey::manual_password(&id))
            .unwrap()
            .map(|secret| secret.expose().to_owned()),
        None
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_under_view_only_registers_the_stored_manual_accounts() {
    let (mut rig, id) = switched_to_view_only().await;
    rig.lab.server.stop();
    rig.restart().await;
    rig.access("view_only from the cache", ManualAccess::ViewOnly)
        .await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&keys(&id)).await;
    assert_eq!(
        rig.lab.engine.password(&format!("manual:{id}")).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deny_unregisters_and_hides_manual_accounts_but_keeps_their_data_and_allow_brings_them_back()
 {
    let rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let id = rig.manual().create(input("sip.example")).await.unwrap();
    rig.keys(&keys(&id)).await;

    change_profile(&rig, denying()).await;
    rig.access("deny", ManualAccess::Deny).await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&["first".to_owned()]).await;

    let snapshot = rig.manual().snapshot();
    let hidden = manual_entries(&snapshot)[0];
    assert_eq!(hidden.status, AccountStatus::DisabledByPolicy);
    assert!(!hidden.visible());
    assert_eq!(hidden.label, None);
    assert_eq!(hidden.manual, None);
    let provisioned = &snapshot.accounts[0];
    assert_eq!(provisioned.origin, AccountOrigin::Provisioned);
    assert!(provisioned.locked);
    assert_eq!(provisioned.status, AccountStatus::Line(LineState::Active));
    let conn = rusqlite::Connection::open(rig.lab.dir.path().join("hail.db")).unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM manual_account", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
    let kept = rig
        .lab
        .store
        .load(&SecretKey::manual_password(&id))
        .unwrap();
    assert_eq!(
        kept.map(|secret| secret.expose().to_owned()).as_deref(),
        Some(PASSWORD)
    );

    assert_eq!(
        rig.manual().create(input("sip.example")).await,
        Err(ManualError::Forbidden)
    );
    assert_eq!(
        rig.manual().update(&id, input("sip.example")).await,
        Err(ManualError::Forbidden)
    );
    assert_eq!(rig.manual().delete(&id).await, Err(ManualError::Forbidden));

    change_profile(&rig, allowing()).await;
    rig.access("allow again", ManualAccess::Allow).await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&keys(&id)).await;
    assert_eq!(
        rig.lab.engine.password(&format!("manual:{id}")).as_deref(),
        Some(PASSWORD)
    );
    assert!(manual_entries(&rig.manual().snapshot())[0].visible());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_returns_the_manual_accounts_while_signed_in_under_deny_keeps_them_off() {
    let mut rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let id = rig.manual().create(input("sip.example")).await.unwrap();
    change_profile(&rig, denying()).await;
    rig.access("deny", ManualAccess::Deny).await;
    rig.manual().sync_now().await.unwrap();
    assert!(manual_keys(&rig.lab.engine).is_empty());

    rig.lab.take().sign_out().await.unwrap();
    rig.access("standalone after sign-out", ManualAccess::Standalone)
        .await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&[format!("manual:{id}")]).await;
    assert_eq!(rig.lab.password("first"), None);
    let snapshot = rig.manual().snapshot();
    assert_eq!(snapshot.accounts.len(), 1);
    assert!(manual_entries(&snapshot)[0].visible());
    rig.manual()
        .update(&id, input("sip.example"))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_revocation_under_deny_returns_the_manual_accounts_with_their_data() {
    let rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let id = rig.manual().create(input("sip.example")).await.unwrap();
    change_profile(&rig, denying()).await;
    rig.access("deny", ManualAccess::Deny).await;
    rig.manual().sync_now().await.unwrap();
    assert!(manual_keys(&rig.lab.engine).is_empty());

    rig.lab.server.push(Push::Event(json!({
        "id": "revoke-1",
        "type": "device_revoked",
        "time": "2026-12-05T10:00:00Z"
    })));
    rig.access("standalone after revocation", ManualAccess::Standalone)
        .await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&[format!("manual:{id}")]).await;
    assert_eq!(
        rig.lab.engine.password(&format!("manual:{id}")).as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(rig.lab.password("first"), None);
    let snapshot = rig.manual().snapshot();
    assert_eq!(
        manual_entries(&snapshot)[0].status,
        AccountStatus::Line(LineState::Active)
    );
    let kept = rig
        .lab
        .store
        .load(&SecretKey::manual_password(&id))
        .unwrap();
    assert_eq!(
        kept.map(|secret| secret.expose().to_owned()).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn following_a_new_session_after_sign_out_applies_its_policy() {
    let mut rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let id = rig.manual().create(input("sip.example")).await.unwrap();
    rig.lab.take().sign_out().await.unwrap();
    rig.access("standalone after sign-out", ManualAccess::Standalone)
        .await;
    rig.keys(&[format!("manual:{id}")]).await;

    *lock(&rig.lab.server.fake.profile) = denying();
    rig.lab.sign_in_again().await;
    rig.manual().follow(rig.lab.provisioning()).await.unwrap();
    rig.access("deny from the new session", ManualAccess::Deny)
        .await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&["first".to_owned()]).await;
    assert_eq!(
        manual_entries(&rig.manual().snapshot())[0].status,
        AccountStatus::DisabledByPolicy
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_under_deny_never_registers_manual_accounts() {
    let mut rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    rig.manual().create(input("sip.example")).await.unwrap();
    change_profile(&rig, denying()).await;
    rig.access("deny", ManualAccess::Deny).await;
    rig.manual().sync_now().await.unwrap();
    rig.lab.server.stop();
    let before = rig.lab.log().len();

    rig.restart().await;
    rig.access("deny from the cache", ManualAccess::Deny).await;
    rig.manual().sync_now().await.unwrap();
    rig.lab
        .settled("offline", |snapshot| {
            snapshot.status == ProvisioningStatus::Offline
        })
        .await;
    assert!(manual_keys(&rig.lab.engine).is_empty());
    assert!(
        !rig.lab.log()[before..]
            .iter()
            .any(|line| line.starts_with("apply manual:"))
    );
    assert_eq!(
        manual_entries(&rig.manual().snapshot())[0].status,
        AccountStatus::DisabledByPolicy
    );
    assert_eq!(rig.lab.password("first").as_deref(), Some(FIRST));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_without_a_known_policy_keeps_manual_accounts_off() {
    let mut rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    rig.manual().create(input("sip.example")).await.unwrap();
    rig.lab.server.stop();
    rig.lab.halt().await;
    let conn = rusqlite::Connection::open(rig.lab.dir.path().join("hail.db")).unwrap();
    conn.execute("DELETE FROM provisioning_profile", [])
        .unwrap();
    drop(conn);
    if let Some(manual) = rig.manual.take() {
        manual.shutdown().await;
    }
    lock(&rig.lab.engine.lines).clear();
    rig.lab.launch();
    rig.attach(rig.lab.engine.clone()).await;
    rig.lab
        .settled("offline", |snapshot| {
            snapshot.status == ProvisioningStatus::Offline
        })
        .await;
    rig.manual().sync_now().await.unwrap();
    assert_eq!(rig.manual().snapshot().access, ManualAccess::Pending);
    assert!(manual_keys(&rig.lab.engine).is_empty());
    assert_eq!(
        rig.manual().create(input("sip.example")).await,
        Err(ManualError::Forbidden)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn allow_domains_keeps_only_the_listed_domains() {
    let rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let listed = rig.manual().create(input("sip.example")).await.unwrap();
    let other = rig.manual().create(input("other.example")).await.unwrap();
    rig.keys(&[
        "first".to_owned(),
        format!("manual:{listed}"),
        format!("manual:{other}"),
    ])
    .await;

    change_profile(
        &rig,
        with_policy(
            allowing(),
            json!({"manual_accounts": "allow_domains", "manual_account_domains": ["SIP.example"]}),
        ),
    )
    .await;
    rig.access(
        "allow_domains",
        ManualAccess::AllowDomains(vec!["sip.example".to_owned()]),
    )
    .await;
    rig.manual().sync_now().await.unwrap();
    rig.keys(&keys(&listed)).await;
    let snapshot = rig.manual().snapshot();
    let by_id = |id: &str| {
        manual_entries(&snapshot)
            .into_iter()
            .find(|entry| entry.id.as_deref() == Some(id))
            .unwrap()
            .status
            .clone()
    };
    assert_eq!(by_id(&other), AccountStatus::DisabledByPolicy);
    assert_eq!(by_id(&listed), AccountStatus::Line(LineState::Active));
    assert_eq!(
        rig.manual().create(input("other.example")).await,
        Err(ManualError::Forbidden)
    );
    assert_eq!(
        rig.manual().update(&listed, input("other.example")).await,
        Err(ManualError::Forbidden)
    );
    assert_eq!(
        rig.manual().update(&other, input("sip.example")).await,
        Err(ManualError::Forbidden)
    );
    rig.manual().create(input("sip.example")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_manual_account_never_shares_an_engine_key_or_an_api_id_with_a_provisioned_one() {
    let rig = Rig::start(allowing(), &[("first", FIRST)]).await;
    rig.online().await;
    let id = rig.manual().create(input("sip.example")).await.unwrap();
    lock(&rig.lab.server.fake.passwords).insert(id.clone(), "twin-pw".to_owned());
    change_profile(
        &rig,
        profile(vec![
            account("first", "pbx.example"),
            account(&id, "pbx.example"),
        ]),
    )
    .await;
    rig.keys(&["first".to_owned(), id.clone(), format!("manual:{id}")])
        .await;

    assert_eq!(
        rig.manual().update("first", input("sip.example")).await,
        Err(ManualError::NotFound)
    );
    assert_eq!(
        rig.manual().delete("first").await,
        Err(ManualError::NotFound)
    );
    let mut changed = input("sip.example");
    changed.username = "grace".to_owned();
    rig.manual().update(&id, changed).await.unwrap();
    assert_eq!(
        lock(&rig.lab.engine.lines)[&id].line.account.aor,
        format!("sip:{id}@pbx.example")
    );
    assert_eq!(
        lock(&rig.lab.engine.lines)[&format!("manual:{id}")]
            .line
            .account
            .aor,
        "sip:grace@sip.example"
    );
    rig.manual().delete(&id).await.unwrap();
    rig.keys(&["first".to_owned(), id.clone()]).await;
    assert_eq!(rig.lab.engine.password(&id).as_deref(), Some("twin-pw"));
}
