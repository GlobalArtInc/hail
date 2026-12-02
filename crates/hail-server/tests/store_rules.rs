mod common;

use common::TestDb;
use hail_proto::profile::{CredentialMode, SipServer, Transport};
use hail_server::store::{
    self, OrgScope, StoreError, assignments, audit, auth_methods, devices, groups, identity_links,
    policies, refresh_families, sessions, sip_accounts, sip_servers, users,
};
use serde_json::json;
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

async fn setup() -> (TestDb, PgPool, OrgScope) {
    let (database, pool) = TestDb::migrated().await;
    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    (database, pool, scope)
}

async fn finish(database: TestDb, pool: PgPool) {
    pool.close().await;
    database.drop_database().await;
}

async fn user(pool: &PgPool, scope: &OrgScope, email: &str) -> users::User {
    users::create(
        pool,
        scope,
        &users::NewUser {
            email: email.to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        },
    )
    .await
    .unwrap()
}

async fn device(pool: &PgPool, scope: &OrgScope, user_id: Uuid) -> devices::Device {
    devices::create(
        pool,
        scope,
        &devices::NewDevice {
            user_id,
            client_id: "hail-desktop".to_owned(),
            platform: "macos".to_owned(),
            app_version: "1.0.0".to_owned(),
            core_version: "1.0.0".to_owned(),
            model: None,
            os_version: None,
        },
    )
    .await
    .unwrap()
}

fn app_session(user_id: Uuid, device_id: Uuid) -> sessions::NewSession {
    sessions::NewSession {
        user_id,
        device_id: Some(device_id),
        client_id: "hail-desktop".to_owned(),
        expires_at: OffsetDateTime::now_utc() + Duration::days(30),
    }
}

fn sip_server(domain: &str) -> SipServer {
    serde_json::from_value(json!({"id": "", "domain": domain})).unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn audit_events_cannot_be_changed_or_removed() {
    let (database, pool, scope) = setup().await;
    let event = audit::append(
        &pool,
        &scope,
        &audit::NewAuditEvent {
            actor: "system".to_owned(),
            action: "dev_mode_enabled".to_owned(),
            target: None,
            details: json!({}),
        },
    )
    .await
    .unwrap();
    for sql in [
        "update audit_event set action = 'forged' where id = $1",
        "delete from audit_event where id = $1",
    ] {
        let error = sqlx::query(sql)
            .bind(event.id)
            .execute(&pool)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("append-only"), "{error}");
    }
    let error = sqlx::query("truncate audit_event")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("append-only"), "{error}");
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn audit_pages_go_back_in_time() {
    let (database, pool, scope) = setup().await;
    for action in ["first", "second", "third"] {
        let event = audit::NewAuditEvent {
            actor: "system".to_owned(),
            action: action.to_owned(),
            target: None,
            details: json!({}),
        };
        audit::append(&pool, &scope, &event).await.unwrap();
    }
    let newest = audit::page(&pool, &scope, None, 2).await.unwrap();
    let older = audit::page(&pool, &scope, Some(newest[1].cursor()), 2)
        .await
        .unwrap();
    let actions: Vec<&str> = newest
        .iter()
        .chain(&older)
        .map(|e| e.action.as_str())
        .collect();
    assert_eq!(actions, ["third", "second", "first"]);
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn user_email_is_unique_regardless_of_case() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "Alice@Own.test").await;
    let found = users::find_by_email(&pool, &scope, "alice@own.TEST")
        .await
        .unwrap();
    assert_eq!(found.map(|user| user.id), Some(alice.id));
    let duplicate = users::create(
        &pool,
        &scope,
        &users::NewUser {
            email: "ALICE@own.test".to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        },
    )
    .await;
    assert!(matches!(duplicate, Err(StoreError::Conflict { .. })));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn identity_links_are_unique_per_method_and_subject() {
    let (database, pool, scope) = setup().await;
    let method = auth_methods::MethodRow {
        id: "local".to_owned(),
        kind: "password".to_owned(),
        label: "Hail account".to_owned(),
        enabled: true,
        position: 0,
        config: json!({}),
    };
    auth_methods::create(&pool, &scope, &method).await.unwrap();
    let alice = user(&pool, &scope, "alice@own.test").await;
    let bob = user(&pool, &scope, "bob@own.test").await;
    identity_links::create(&pool, &scope, alice.id, "local", "alice")
        .await
        .unwrap();
    let taken = identity_links::create(&pool, &scope, bob.id, "local", "alice").await;
    assert!(matches!(taken, Err(StoreError::Conflict { .. })));
    let link = identity_links::find(&pool, &scope, "local", "alice")
        .await
        .unwrap();
    assert_eq!(link.map(|link| link.user_id), Some(alice.id));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn enabled_methods_are_listed_in_order() {
    let (database, pool, scope) = setup().await;
    for (id, enabled, position) in [("sso", true, 2), ("off", false, 0), ("local", true, 1)] {
        let method = auth_methods::MethodRow {
            id: id.to_owned(),
            kind: "password".to_owned(),
            label: id.to_owned(),
            enabled,
            position,
            config: json!({"secret": "never printed"}),
        };
        auth_methods::create(&pool, &scope, &method).await.unwrap();
    }
    let methods = auth_methods::list_enabled_ordered(&pool, &scope)
        .await
        .unwrap();
    let ids: Vec<&str> = methods.iter().map(|method| method.id.as_str()).collect();
    assert_eq!(ids, ["local", "sso"]);
    assert!(!format!("{methods:?}").contains("never printed"));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn sip_server_settings_are_checked_by_the_profile_type() {
    let (database, pool, scope) = setup().await;
    let mut server = sip_server("pbx.own.test");
    server.port = Some(5061);
    server.transport = Transport::Tls;
    server.voicemail_number = Some("*97".to_owned());
    let created = sip_servers::create(&pool, &scope, &server).await.unwrap();
    server.id = created.id.to_string();
    let read = sip_servers::find(&pool, &scope, created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read.server, server);

    sqlx::query(
        "update sip_server set settings = '{\"transport\": \"carrier-pigeon\"}' where id = $1",
    )
    .bind(created.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        sip_servers::find(&pool, &scope, created.id).await,
        Err(StoreError::Malformed("settings"))
    ));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn user_accounts_come_from_direct_and_group_assignments() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "alice@own.test").await;
    let server = sip_servers::create(&pool, &scope, &sip_server("pbx.own.test"))
        .await
        .unwrap();
    let mut accounts = Vec::new();
    for aor in ["sip:100@pbx", "sip:200@pbx", "sip:300@pbx"] {
        let fields = sip_accounts::SipAccountFields {
            sip_server_id: server.id,
            aor: aor.to_owned(),
            auth_user: None,
            display_name: None,
            call_display: None,
            credential_mode: CredentialMode::Static,
            unique_user_per_registration: false,
        };
        accounts.push(sip_accounts::create(&pool, &scope, &fields).await.unwrap());
    }
    let staff = groups::create(&pool, &scope, "staff", groups::GroupSource::Local)
        .await
        .unwrap();
    groups::add_member(&pool, &scope, staff.id, alice.id)
        .await
        .unwrap();
    let direct = assignments::AssignmentTarget::User(alice.id);
    let shared = assignments::AssignmentTarget::Group(staff.id);
    assignments::assign(&pool, &scope, accounts[0].id, direct, 2)
        .await
        .unwrap();
    assignments::assign(&pool, &scope, accounts[1].id, shared, 1)
        .await
        .unwrap();
    let mine: Vec<Uuid> = assignments::accounts_for_user(&pool, &scope, alice.id)
        .await
        .unwrap()
        .iter()
        .map(|account| account.id)
        .collect();
    assert_eq!(mine, [accounts[1].id, accounts[0].id]);
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn one_policy_per_target_is_upserted() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "alice@own.test").await;
    let target = policies::PolicyScope::User(alice.id);
    let first = policies::upsert(&pool, &scope, target, &json!({"recording": "off"}), &[])
        .await
        .unwrap();
    let locked = ["recording".to_owned()];
    let second = policies::upsert(
        &pool,
        &scope,
        target,
        &json!({"recording": "always"}),
        &locked,
    )
    .await
    .unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(second.locked_keys, locked);
    policies::upsert(&pool, &scope, policies::PolicyScope::Org, &json!({}), &[])
        .await
        .unwrap();
    assert_eq!(policies::list(&pool, &scope).await.unwrap().len(), 2);
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_new_session_replaces_the_live_session_of_its_device() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "alice@own.test").await;
    let laptop = device(&pool, &scope, alice.id).await;
    let first = sessions::create(&pool, &scope, &app_session(alice.id, laptop.id))
        .await
        .unwrap();
    let second = sessions::create(&pool, &scope, &app_session(alice.id, laptop.id))
        .await
        .unwrap();
    let first = sessions::find(&pool, &scope, first.id)
        .await
        .unwrap()
        .unwrap();
    let now = OffsetDateTime::now_utc();
    assert!(!first.is_live(now) && second.is_live(now));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn revoking_a_device_ends_its_sessions_for_good() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "alice@own.test").await;
    let laptop = device(&pool, &scope, alice.id).await;
    let session = sessions::create(&pool, &scope, &app_session(alice.id, laptop.id))
        .await
        .unwrap();
    let family = refresh_families::create(&pool, &scope, session.id, &[1; 32])
        .await
        .unwrap();

    let revoked = devices::revoke(&pool, &scope, laptop.id).await.unwrap();
    assert_eq!(revoked.status, devices::DeviceStatus::Revoked);
    let session = sessions::find(&pool, &scope, session.id)
        .await
        .unwrap()
        .unwrap();
    assert!(!session.is_live(OffsetDateTime::now_utc()));
    let family = refresh_families::find(&pool, &scope, family.id)
        .await
        .unwrap()
        .unwrap();
    assert!(family.revoked_at.is_some());
    assert!(
        devices::active_for_user(&pool, &scope, alice.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        sessions::create(&pool, &scope, &app_session(alice.id, laptop.id)).await,
        Err(StoreError::Inactive)
    ));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_console_sessions_have_no_device() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "alice@own.test").await;
    let mut console = sessions::NewSession {
        user_id: alice.id,
        device_id: None,
        client_id: "hail-console".to_owned(),
        expires_at: OffsetDateTime::now_utc() + Duration::hours(8),
    };
    sessions::create(&pool, &scope, &console).await.unwrap();
    console.client_id = "hail-desktop".to_owned();
    assert!(matches!(
        sessions::create(&pool, &scope, &console).await,
        Err(StoreError::Invalid { .. })
    ));
    finish(database, pool).await;
}

async fn live_session(pool: &PgPool, scope: &OrgScope) -> (users::User, sessions::Session) {
    let alice = user(pool, scope, "alice@own.test").await;
    let laptop = device(pool, scope, alice.id).await;
    let session = sessions::create(pool, scope, &app_session(alice.id, laptop.id))
        .await
        .unwrap();
    (alice, session)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn session_client_must_match_its_device() {
    let (database, pool, scope) = setup().await;
    let alice = user(&pool, &scope, "alice@own.test").await;
    let laptop = device(&pool, &scope, alice.id).await;
    let mut session = app_session(alice.id, laptop.id);
    session.client_id = "hail-ios".to_owned();
    assert!(matches!(
        sessions::create(&pool, &scope, &session).await,
        Err(StoreError::Reference { .. })
    ));
    session.client_id = "hail-web".to_owned();
    assert!(matches!(
        sessions::create(&pool, &scope, &session).await,
        Err(StoreError::Invalid { .. })
    ));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disabling_a_user_ends_sessions_and_blocks_new_ones() {
    let (database, pool, scope) = setup().await;
    let (alice, session) = live_session(&pool, &scope).await;
    let family = refresh_families::create(&pool, &scope, session.id, &[1; 32])
        .await
        .unwrap();
    users::disable(&pool, &scope, alice.id).await.unwrap();
    let now = OffsetDateTime::now_utc();
    let sessions = sessions::list_for_user(&pool, &scope, alice.id)
        .await
        .unwrap();
    assert!(sessions.iter().all(|session| !session.is_live(now)));
    let family = refresh_families::find(&pool, &scope, family.id)
        .await
        .unwrap()
        .unwrap();
    assert!(family.revoked_at.is_some());
    let device_id = session.device_id.unwrap();
    assert!(matches!(
        sessions::create(&pool, &scope, &app_session(alice.id, device_id)).await,
        Err(StoreError::Inactive)
    ));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn refresh_tokens_rotate_by_generation() {
    let (database, pool, scope) = setup().await;
    let (_, session) = live_session(&pool, &scope).await;
    let family = refresh_families::create(&pool, &scope, session.id, &[1; 32])
        .await
        .unwrap();
    for (presented, next) in [([1; 32], [2; 32]), ([2; 32], [3; 32])] {
        assert_eq!(
            refresh_families::rotate(&pool, &scope, &presented, &next)
                .await
                .unwrap(),
            refresh_families::RotateOutcome::Rotated {
                family_id: family.id
            }
        );
    }
    let tokens = refresh_families::tokens(&pool, &scope, family.id)
        .await
        .unwrap();
    let states: Vec<(i32, refresh_families::TokenStatus)> = tokens
        .iter()
        .map(|token| (token.generation, token.status))
        .collect();
    use refresh_families::TokenStatus::{Current, Rotated};
    assert_eq!(states, [(0, Rotated), (1, Rotated), (2, Current)]);
    assert_eq!(
        refresh_families::rotate(&pool, &scope, &[5; 32], &[6; 32])
            .await
            .unwrap(),
        refresh_families::RotateOutcome::Unknown
    );
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn any_reused_refresh_token_revokes_the_family_and_session() {
    for reused in [[1; 32], [2; 32]] {
        let (database, pool, scope) = setup().await;
        let (_, session) = live_session(&pool, &scope).await;
        let family = refresh_families::create(&pool, &scope, session.id, &[1; 32])
            .await
            .unwrap();
        refresh_families::rotate(&pool, &scope, &[1; 32], &[2; 32])
            .await
            .unwrap();
        refresh_families::rotate(&pool, &scope, &[2; 32], &[3; 32])
            .await
            .unwrap();
        assert_eq!(
            refresh_families::rotate(&pool, &scope, &reused, &[4; 32])
                .await
                .unwrap(),
            refresh_families::RotateOutcome::ReuseDetected {
                family_id: family.id
            }
        );
        let session = sessions::find(&pool, &scope, session.id)
            .await
            .unwrap()
            .unwrap();
        assert!(!session.is_live(OffsetDateTime::now_utc()));
        assert_eq!(
            refresh_families::rotate(&pool, &scope, &[3; 32], &[4; 32])
                .await
                .unwrap(),
            refresh_families::RotateOutcome::Revoked
        );
        finish(database, pool).await;
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn refresh_needs_a_live_session() {
    let (database, pool, scope) = setup().await;
    let (_, session) = live_session(&pool, &scope).await;
    refresh_families::create(&pool, &scope, session.id, &[1; 32])
        .await
        .unwrap();
    sqlx::query(
        "update session set expires_at = created_at + interval '1 microsecond' where id = $1",
    )
    .bind(session.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        refresh_families::rotate(&pool, &scope, &[1; 32], &[2; 32])
            .await
            .unwrap(),
        refresh_families::RotateOutcome::Revoked
    );
    let bob = user(&pool, &scope, "bob@own.test").await;
    let laptop = device(&pool, &scope, bob.id).await;
    let revoked = sessions::create(&pool, &scope, &app_session(bob.id, laptop.id))
        .await
        .unwrap();
    refresh_families::create(&pool, &scope, revoked.id, &[3; 32])
        .await
        .unwrap();
    sessions::revoke(&pool, &scope, revoked.id).await.unwrap();
    assert_eq!(
        refresh_families::rotate(&pool, &scope, &[3; 32], &[4; 32])
            .await
            .unwrap(),
        refresh_families::RotateOutcome::Revoked
    );
    assert!(matches!(
        refresh_families::create(&pool, &scope, revoked.id, &[5; 32]).await,
        Err(StoreError::Inactive)
    ));
    finish(database, pool).await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn debug_output_hides_hashes_and_method_config() {
    let (database, pool, scope) = setup().await;
    let (_, session) = live_session(&pool, &scope).await;
    let family = refresh_families::create(&pool, &scope, session.id, &[0xAB; 32])
        .await
        .unwrap();
    let tokens = refresh_families::tokens(&pool, &scope, family.id)
        .await
        .unwrap();
    let printed = format!("{family:?} {tokens:?}");
    assert!(!printed.contains("171, 171"), "{printed}");
    let method = auth_methods::MethodRow {
        id: "local".to_owned(),
        kind: "password".to_owned(),
        label: "Hail account".to_owned(),
        enabled: true,
        position: 0,
        config: json!({"client_secret": "hunter2"}),
    };
    assert!(!format!("{method:?}").contains("hunter2"));
    finish(database, pool).await;
}
