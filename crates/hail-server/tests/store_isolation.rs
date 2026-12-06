mod common;
mod isolation_support;

use common::TestDb;
use hail_proto::profile::CredentialMode;
use hail_server::store::{
    StoreError, admin_roles, assignments, audit, auth_methods, authorization_codes, devices,
    directory, events, groups, identity_links, known_networks, organisations, policies,
    refresh_families, sessions, signin_failures, signin_keys, signin_sessions, signing_keys,
    sip_accounts, sip_servers, user_passwords, users,
};
use isolation_support::{
    FOREIGN_CODE_HASH, FOREIGN_FAILURE_KEY, FOREIGN_HASH, FOREIGN_NETWORK_KEY, FOREIGN_SIGNIN_HASH,
    fingerprint, foreign_organisation, own_organisation, sip_server,
};
use serde_json::json;
use time::{Duration, OffsetDateTime};

macro_rules! not_found {
    ($call:expr) => {
        let result = $call;
        assert!(
            matches!(result, Err(StoreError::NotFound)),
            "{}: {result:?}",
            stringify!($call)
        );
    };
}

macro_rules! refused {
    ($call:expr) => {
        let result = $call;
        assert!(
            matches!(
                result,
                Err(StoreError::Reference { .. }) | Err(StoreError::NotFound)
            ),
            "{}: {result:?}",
            stringify!($call)
        );
    };
}

macro_rules! nothing {
    ($call:expr) => {
        let result = $call.unwrap();
        assert!(result.is_none(), "{}: {result:?}", stringify!($call));
    };
}

macro_rules! empty {
    ($call:expr) => {
        let result = $call.unwrap();
        assert!(result.is_empty(), "{}: {result:?}", stringify!($call));
    };
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn every_store_function_ignores_another_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let own_server = sip_servers::create(&pool, &scope, &sip_server("pbx.own.test"))
        .await
        .unwrap();
    let own_group = groups::create(&pool, &scope, "own staff", groups::GroupSource::Local)
        .await
        .unwrap();
    let f = foreign_organisation(&pool).await;
    let before = fingerprint(&pool, f.org).await;
    let p = &pool;
    let s = &scope;

    assert_eq!(organisations::get(p, s).await.unwrap().id, s.org_id());

    nothing!(users::find_by_id(p, s, f.user).await);
    nothing!(users::find_by_email(p, s, "bob@other.test").await);
    assert!(
        users::list(p, s)
            .await
            .unwrap()
            .iter()
            .all(|u| u.id == own_user.id)
    );
    let changes = users::UserChanges {
        email: "mallory@own.test".to_owned(),
        display_name: None,
        attributes: json!({}),
        must_change_password: true,
    };
    not_found!(users::update(p, s, f.user, &changes).await);
    not_found!(users::set_status(p, s, f.user, users::UserStatus::Disabled).await);
    not_found!(users::disable(p, s, f.user).await);

    nothing!(groups::find_by_id(p, s, f.group).await);
    assert!(
        groups::list(p, s)
            .await
            .unwrap()
            .iter()
            .all(|g| g.id == own_group.id)
    );
    not_found!(groups::rename(p, s, f.group, "taken").await);
    not_found!(groups::delete(p, s, f.group).await);
    refused!(groups::add_member(p, s, f.group, own_user.id).await);
    refused!(groups::add_member(p, s, own_group.id, f.user).await);
    not_found!(groups::remove_member(p, s, f.group, f.user).await);
    empty!(groups::members(p, s, f.group).await);
    empty!(groups::groups_of_user(p, s, f.user).await);

    refused!(identity_links::create(p, s, f.user, "other-sso", "eve").await);
    nothing!(identity_links::find(p, s, "other-sso", "bob").await);
    empty!(identity_links::list_for_user(p, s, f.user).await);
    not_found!(identity_links::delete(p, s, f.link).await);

    let method = auth_methods::MethodRow {
        id: "other-sso".to_owned(),
        kind: "oidc".to_owned(),
        label: "Hijacked".to_owned(),
        enabled: false,
        position: 9,
        config: json!({}),
    };
    empty!(auth_methods::list_enabled_ordered(p, s).await);
    empty!(auth_methods::list(p, s).await);
    nothing!(auth_methods::find(p, s, "other-sso").await);
    not_found!(auth_methods::update(p, s, &method).await);
    not_found!(auth_methods::delete(p, s, "other-sso").await);

    refused!(admin_roles::grant(p, s, f.user, admin_roles::AdminRole::Admin).await);
    not_found!(admin_roles::revoke(p, s, f.user, admin_roles::AdminRole::Admin).await);
    empty!(admin_roles::roles_of(p, s, f.user).await);
    empty!(admin_roles::holders(p, s, admin_roles::AdminRole::Admin).await);

    nothing!(sip_servers::find(p, s, f.server).await);
    assert!(
        sip_servers::list(p, s)
            .await
            .unwrap()
            .iter()
            .all(|r| r.id == own_server.id)
    );
    not_found!(sip_servers::update(p, s, f.server, &sip_server("evil.test")).await);
    not_found!(sip_servers::delete(p, s, f.server).await);

    let fields = |server| sip_accounts::SipAccountFields {
        sip_server_id: server,
        aor: "sip:1@evil".to_owned(),
        auth_user: None,
        display_name: None,
        call_display: None,
        credential_mode: CredentialMode::Static,
        unique_user_per_registration: false,
    };
    refused!(sip_accounts::create(p, s, &fields(f.server)).await);
    nothing!(sip_accounts::find(p, s, f.account).await);
    empty!(sip_accounts::list(p, s).await);
    not_found!(sip_accounts::update(p, s, f.account, &fields(own_server.id)).await);
    not_found!(sip_accounts::set_secret_ref(p, s, f.account, Some("evil")).await);
    not_found!(sip_accounts::delete(p, s, f.account).await);

    let to_user = assignments::AssignmentTarget::User(f.user);
    refused!(assignments::assign(p, s, f.account, to_user, 0).await);
    not_found!(assignments::unassign(p, s, f.assignment).await);
    empty!(assignments::list_for_account(p, s, f.account).await);
    empty!(assignments::accounts_for_user(p, s, f.user).await);

    let user_policy = policies::PolicyScope::User(f.user);
    nothing!(policies::find(p, s, user_policy).await);
    nothing!(policies::find(p, s, policies::PolicyScope::Org).await);
    empty!(policies::list(p, s).await);
    not_found!(policies::delete(p, s, user_policy).await);
    not_found!(policies::delete(p, s, policies::PolicyScope::Org).await);
    refused!(policies::upsert(p, s, user_policy, &json!({}), &[]).await);
    let foreign_layer: uuid::Uuid =
        sqlx::query_scalar("select id from policy where org_id = $1 and scope = 'org'")
            .bind(f.org)
            .fetch_one(p)
            .await
            .unwrap();
    let mut tx = p.begin().await.unwrap();
    refused!(policies::lock_for_write(&mut tx, s, user_policy).await);
    drop(tx);
    let mut tx = p.begin().await.unwrap();
    let own_layer = policies::lock_for_write(&mut tx, s, policies::PolicyScope::Org)
        .await
        .unwrap();
    assert_ne!(own_layer.id, foreign_layer);
    assert_eq!(own_layer.version, 0);
    not_found!(policies::replace(&mut tx, s, foreign_layer, &json!({"x": 1}), &[]).await);
    empty!(auth_methods::lock_all(&mut tx, s).await);
    not_found!(auth_methods::version_of(&mut tx, s, "other-sso").await);
    not_found!(auth_methods::save(&mut tx, s, &method).await);
    drop(tx);
    empty!(auth_methods::list_versioned(p, s).await);

    let device = devices::NewDevice {
        user_id: f.user,
        client_id: "hail-desktop".to_owned(),
        platform: "macos".to_owned(),
        app_version: "1.0.0".to_owned(),
        core_version: "1.0.0".to_owned(),
        model: None,
        os_version: None,
    };
    refused!(devices::create(p, s, &device).await);
    nothing!(devices::find(p, s, f.device).await);
    empty!(devices::active_for_user(p, s, f.user).await);
    not_found!(devices::touch(p, s, f.device, "9.9.9", "9.9.9").await);
    not_found!(devices::revoke(p, s, f.device).await);

    let session = sessions::NewSession {
        user_id: f.user,
        device_id: Some(f.device),
        client_id: "hail-desktop".to_owned(),
        expires_at: OffsetDateTime::now_utc() + Duration::days(1),
    };
    refused!(sessions::create(p, s, &session).await);
    refused!(sessions::create_at(p, s, &session, OffsetDateTime::now_utc()).await);
    empty!(sessions::live_for_device(p, s, f.device).await);
    nothing!(sessions::find(p, s, f.session).await);
    empty!(sessions::list_for_user(p, s, f.user).await);
    not_found!(sessions::revoke(p, s, f.session).await);
    assert_eq!(
        sessions::revoke_for_device(p, s, f.device).await.unwrap(),
        0
    );

    refused!(refresh_families::create(p, s, f.session, &[7; 32]).await);
    nothing!(refresh_families::find(p, s, f.family).await);
    empty!(refresh_families::tokens(p, s, f.family).await);
    nothing!(refresh_families::find_by_token(p, s, &FOREIGN_HASH).await);
    assert_eq!(
        refresh_families::delete_rotated_before(
            p,
            s,
            OffsetDateTime::now_utc() + Duration::days(9)
        )
        .await
        .unwrap(),
        0
    );
    nothing!(sessions::authorization(p, s, f.session).await);
    let later = OffsetDateTime::now_utc() + Duration::days(9);
    not_found!(sessions::extend(p, s, f.session, later).await);
    not_found!(sessions::end_lifetime_at(p, s, f.session, later).await);
    let details = devices::DeviceDetails::default();
    not_found!(devices::update_details(p, s, f.device, f.user, &details).await);

    assert_eq!(
        events::position(p, s, f.user).await.unwrap(),
        events::Position::default()
    );
    let reader = events::Reader {
        user_id: f.user,
        session_id: f.session,
        device_id: Some(f.device),
    };
    empty!(events::after(p, s, &reader, 0, 10).await);
    assert_eq!(
        events::delete_older_than(p, s, Duration::ZERO)
            .await
            .unwrap(),
        0
    );

    for matching in [
        directory::Matching::Everyone,
        directory::Matching::Prefix("9".to_owned()),
        directory::Matching::Fuzzy("bob@other".to_owned()),
    ] {
        let search = directory::Search {
            matching,
            after: None,
            limit: 50,
        };
        let page = directory::search(p, s, &search).await.unwrap();
        assert!(page.entries.iter().all(|e| e.id == own_user.id), "{page:?}");
    }

    let now = OffsetDateTime::now_utc();
    nothing!(signing_keys::active(p, s).await);
    empty!(signing_keys::verifying(p, s, now).await);
    empty!(signing_keys::list(p, s).await);
    not_found!(signing_keys::retire(p, s, &"K".repeat(43), now, now).await);
    nothing!(signing_keys::request_rotation(p, s, now).await);
    empty!(signing_keys::delete_expired(p, s, later).await);
    empty!(signing_keys::delete_retired(p, s).await);
    let own_key = signing_keys::NewSigningKey {
        kid: "O".repeat(43),
        public_key: [11; 32],
        secret_ref: "own".to_owned(),
        created_at: now,
        retire_after: later,
    };
    signing_keys::insert_active(p, s, &own_key).await.unwrap();

    nothing!(authorization_codes::find(p, s, &FOREIGN_CODE_HASH).await);
    let foreign_match = authorization_codes::CodeMatch {
        client_id: "hail-desktop",
        redirect_uri: None,
        code_challenge: &"C".repeat(43),
    };
    nothing!(authorization_codes::consume(p, s, &FOREIGN_CODE_HASH, now, &foreign_match).await);
    nothing!(authorization_codes::record_failure(p, s, f.code, now, 5).await);
    not_found!(authorization_codes::bind_session(p, s, f.code, f.session).await);
    assert_eq!(
        authorization_codes::delete_expired(p, s, later)
            .await
            .unwrap(),
        0
    );
    let foreign_user_code = authorization_codes::NewAuthorizationCode {
        hash: [12; 32],
        client_id: "hail-desktop".to_owned(),
        user_id: f.user,
        code_challenge: "C".repeat(43),
        device_id: None,
        redirect_uri: None,
        created_at: now,
        expires_at: later,
    };
    refused!(authorization_codes::insert(p, s, &foreign_user_code).await);
    assert_eq!(
        refresh_families::rotate(p, s, &FOREIGN_HASH, &[8; 32])
            .await
            .unwrap(),
        refresh_families::RotateOutcome::Unknown
    );
    not_found!(refresh_families::revoke(p, s, f.family).await);

    empty!(audit::page(p, s, None, 100).await);

    nothing!(users::find_for_sign_in(p, s, "bob@other.test").await);
    not_found!(users::set_must_change_password(p, s, f.user, true).await);
    assert_eq!(sessions::revoke_for_user(p, s, f.user).await.unwrap(), 0);
    assert_eq!(
        authorization_codes::delete_unused_for_user(p, s, f.user)
            .await
            .unwrap(),
        0
    );

    nothing!(user_passwords::find(p, s, f.user).await);
    nothing!(user_passwords::find_for_share(p, s, f.user).await);
    nothing!(user_passwords::find_for_update(p, s, f.user).await);
    nothing!(users::status_for_share(p, s, f.user).await);
    nothing!(signin_keys::find(p, s).await);
    assert!(!signin_keys::delete(p, s).await.unwrap());
    refused!(user_passwords::upsert(p, s, f.user, "$argon2id$evil", false).await);
    nothing!(user_passwords::change(p, s, f.user, now, "$argon2id$evil").await);
    assert!(
        !user_passwords::rehash(
            p,
            s,
            f.user,
            "$argon2id$v=19$m=64,t=1,p=1$foreign",
            "$argon2id$evil"
        )
        .await
        .unwrap()
    );

    nothing!(signin_sessions::find_by_hash(p, s, &FOREIGN_SIGNIN_HASH).await);
    nothing!(signin_sessions::lock_active(p, s, f.signin, now).await);
    not_found!(signin_sessions::record_failure(p, s, f.signin, now, later, 5).await);
    let step = signin_sessions::StepChange {
        step: "change_password",
        user_id: f.user,
        credential_changed_at: Some(now),
    };
    not_found!(signin_sessions::advance(p, s, f.signin, &step, now, later).await);
    assert!(!signin_sessions::finish(p, s, f.signin, now).await.unwrap());
    assert_eq!(
        signin_sessions::delete_inactive(p, s, later).await.unwrap(),
        0
    );

    nothing!(signin_failures::state(p, s, &FOREIGN_FAILURE_KEY).await);
    signin_failures::release(p, s, &FOREIGN_FAILURE_KEY, 1)
        .await
        .unwrap();
    assert!(
        !signin_failures::clear(p, s, &FOREIGN_FAILURE_KEY)
            .await
            .unwrap()
    );
    assert_eq!(signin_failures::delete_stale(p, s, later).await.unwrap(), 0);
    let lock_later = move |_: i32| later;
    let counters = [signin_failures::Counter {
        key: &FOREIGN_FAILURE_KEY,
        threshold: 1,
        lock_until: &lock_later,
    }];
    let reserved = signin_failures::reserve(p, s, now, now - Duration::minutes(15), &counters)
        .await
        .unwrap();
    assert!(matches!(
        reserved,
        signin_failures::Reservation::Admitted { triggered } if triggered.len() == 1
            && triggered[0].failures == 1
    ));
    assert!(
        signin_keys::insert(p, s, "00000000-0000-7000-8000-000000000002")
            .await
            .unwrap()
    );
    let long_ago = now - Duration::days(1000);
    assert!(
        !known_networks::is_known(p, s, &FOREIGN_NETWORK_KEY, long_ago)
            .await
            .unwrap()
    );
    refused!(known_networks::record(p, s, &FOREIGN_NETWORK_KEY, f.user, now).await);
    assert_eq!(
        known_networks::keep_latest(p, s, f.user, 0).await.unwrap(),
        0
    );
    assert_eq!(
        known_networks::delete_for_user(p, s, f.user).await.unwrap(),
        0
    );
    assert_eq!(known_networks::delete_stale(p, s, now).await.unwrap(), 0);

    assert_eq!(fingerprint(&pool, f.org).await, before);
    pool.close().await;
    database.drop_database().await;
}
