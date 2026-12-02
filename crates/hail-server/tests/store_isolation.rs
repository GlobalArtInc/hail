mod common;

use common::TestDb;
use hail_proto::profile::{CredentialMode, SipServer};
use hail_server::store::{
    self, OrgScope, StoreError, admin_roles, assignments, audit, auth_methods, authorization_codes,
    devices, groups, identity_links, known_networks, organisations, policies, refresh_families,
    sessions, signin_failures, signin_keys, signin_sessions, signing_keys, sip_accounts,
    sip_servers, user_passwords, users,
};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const FOREIGN_HASH: [u8; 32] = [9; 32];
const FOREIGN_CODE_HASH: [u8; 32] = [10; 32];
const FOREIGN_SIGNIN_HASH: [u8; 32] = [13; 32];
const FOREIGN_FAILURE_KEY: [u8; 32] = [14; 32];
const FOREIGN_NETWORK_KEY: [u8; 32] = [15; 32];

const OWNED_TABLES: [&str; 23] = [
    "app_user",
    "app_group",
    "group_member",
    "auth_method",
    "identity_link",
    "admin_role",
    "sip_server",
    "sip_account",
    "assignment",
    "policy",
    "device",
    "session",
    "refresh_family",
    "refresh_token",
    "audit_event",
    "secret",
    "signing_key",
    "authorization_code",
    "user_password",
    "signin_session",
    "signin_failure",
    "signin_key",
    "known_network",
];

struct Foreign {
    org: Uuid,
    user: Uuid,
    group: Uuid,
    link: Uuid,
    server: Uuid,
    account: Uuid,
    assignment: Uuid,
    device: Uuid,
    session: Uuid,
    family: Uuid,
    code: Uuid,
    signin: Uuid,
}

async fn foreign_organisation(pool: &PgPool) -> Foreign {
    let f = Foreign {
        org: Uuid::now_v7(),
        user: Uuid::now_v7(),
        group: Uuid::now_v7(),
        link: Uuid::now_v7(),
        server: Uuid::now_v7(),
        account: Uuid::now_v7(),
        assignment: Uuid::now_v7(),
        device: Uuid::now_v7(),
        session: Uuid::now_v7(),
        family: Uuid::now_v7(),
        code: Uuid::now_v7(),
        signin: Uuid::now_v7(),
    };
    let fresh = Uuid::now_v7;
    let statements: Vec<(&str, Vec<Uuid>)> = vec![
        (
            "insert into organisation (id, name, slug) values ($1, 'Other', 'other')",
            vec![f.org],
        ),
        (
            "insert into app_user (id, org_id, email) values ($2, $1, 'bob@other.test')",
            vec![f.org, f.user],
        ),
        (
            "insert into app_group (id, org_id, name) values ($2, $1, 'other staff')",
            vec![f.org, f.group],
        ),
        (
            "insert into group_member (org_id, group_id, user_id) values ($1, $2, $3)",
            vec![f.org, f.group, f.user],
        ),
        (
            "insert into auth_method (org_id, id, kind, label) values ($1, 'other-sso', 'oidc', 'SSO')",
            vec![f.org],
        ),
        (
            "insert into identity_link (id, org_id, user_id, method_id, subject) \
             values ($2, $1, $3, 'other-sso', 'bob')",
            vec![f.org, f.link, f.user],
        ),
        (
            "insert into admin_role (org_id, user_id, role) values ($1, $2, 'admin')",
            vec![f.org, f.user],
        ),
        (
            "insert into sip_server (id, org_id, domain) values ($2, $1, 'pbx.other.test')",
            vec![f.org, f.server],
        ),
        (
            "insert into sip_account (id, org_id, sip_server_id, aor) values ($2, $1, $3, 'sip:9@other')",
            vec![f.org, f.account, f.server],
        ),
        (
            "insert into assignment (id, org_id, account_id, user_id) values ($2, $1, $3, $4)",
            vec![f.org, f.assignment, f.account, f.user],
        ),
        (
            "insert into policy (id, org_id, scope) values ($2, $1, 'org')",
            vec![f.org, fresh()],
        ),
        (
            "insert into policy (id, org_id, scope, scope_id) values ($2, $1, 'user', $3)",
            vec![f.org, fresh(), f.user],
        ),
        (
            "insert into device (id, org_id, user_id, client_id, platform, app_version, core_version) \
             values ($2, $1, $3, 'hail-desktop', 'macos', '1.0.0', '1.0.0')",
            vec![f.org, f.device, f.user],
        ),
        (
            "insert into session (id, org_id, user_id, device_id, client_id, expires_at) \
             values ($2, $1, $3, $4, 'hail-desktop', now() + interval '1 day')",
            vec![f.org, f.session, f.user, f.device],
        ),
        (
            "insert into refresh_family (id, org_id, session_id) values ($2, $1, $3)",
            vec![f.org, f.family, f.session],
        ),
        (
            "insert into refresh_token (id, org_id, family_id, hash, generation, status) \
             values ($2, $1, $3, decode(repeat('09', 32), 'hex'), 0, 'current')",
            vec![f.org, fresh(), f.family],
        ),
        (
            "insert into audit_event (id, org_id, actor, action) values ($2, $1, 'system', 'other.event')",
            vec![f.org, fresh()],
        ),
        (
            "insert into signing_key (org_id, kid, public_key, secret_ref, retire_after) \
             values ($1, repeat('K', 43), decode(repeat('0b', 32), 'hex'), 'other-active', now())",
            vec![f.org],
        ),
        (
            "insert into signing_key (org_id, kid, public_key, secret_ref, status, retire_after, \
             retired_at, delete_after) values ($1, repeat('R', 43), decode(repeat('0c', 32), 'hex'), \
             'other-retired', 'retired', now(), now(), now() - interval '1 hour')",
            vec![f.org],
        ),
        (
            "insert into authorization_code (id, org_id, hash, client_id, user_id, code_challenge, \
             created_at, expires_at) values ($2, $1, decode(repeat('0a', 32), 'hex'), 'hail-desktop', \
             $3, repeat('C', 43), now(), now() + interval '1 hour')",
            vec![f.org, f.code, f.user],
        ),
        (
            "insert into user_password (org_id, user_id, hash, changed_at) \
             values ($1, $2, '$argon2id$v=19$m=64,t=1,p=1$foreign', now())",
            vec![f.org, f.user],
        ),
        (
            "insert into signin_session (id, org_id, session_hash, method_id, user_id, step, \
             client_id, code_challenge, credential_changed_at, created_at, last_used_at, expires_at) \
             values ($2, $1, decode(repeat('0d', 32), 'hex'), 'other-sso', $3, 'credentials', \
             'hail-desktop', repeat('C', 43), now(), now(), now(), now() + interval '1 hour')",
            vec![f.org, f.signin, f.user],
        ),
        (
            "insert into signin_failure (org_id, username_hash, window_start, last_failure_at, count) \
             values ($1, decode(repeat('0e', 32), 'hex'), now() - interval '1 day', \
             now() - interval '1 day', 3)",
            vec![f.org],
        ),
        (
            "insert into signin_key (org_id, secret_ref) \
             values ($1, '00000000-0000-7000-8000-000000000001')",
            vec![f.org],
        ),
        (
            "insert into known_network (org_id, network_key, user_id, last_success_at) \
             values ($1, decode(repeat('0f', 32), 'hex'), $2, now() - interval '400 days')",
            vec![f.org, f.user],
        ),
    ];
    for (sql, ids) in statements {
        let mut query = sqlx::query(sql);
        for id in ids {
            query = query.bind(id);
        }
        query.execute(pool).await.unwrap();
    }
    f
}

async fn fingerprint(pool: &PgPool, org: Uuid) -> Vec<String> {
    let mut prints = Vec::new();
    for table in std::iter::once("organisation").chain(OWNED_TABLES) {
        let key = if table == "organisation" {
            "id"
        } else {
            "org_id"
        };
        let sql = format!(
            "select coalesce(md5(string_agg(to_jsonb(t)::text, ',' order by to_jsonb(t)::text)), '') \
             from {table} t where {key} = $1"
        );
        let print: String = sqlx::query_scalar(AssertSqlSafe(sql))
            .bind(org)
            .fetch_one(pool)
            .await
            .unwrap();
        prints.push(format!("{table}:{print}"));
    }
    prints
}

async fn own_organisation(pool: &PgPool) -> (OrgScope, users::User) {
    let scope = store::ensure_single_organisation(pool, "Own", "own")
        .await
        .unwrap();
    let user = users::create(
        pool,
        &scope,
        &users::NewUser {
            email: "alice@own.test".to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        },
    )
    .await
    .unwrap();
    (scope, user)
}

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
async fn scope_requires_exactly_one_organisation() {
    let (database, pool) = TestDb::migrated().await;
    assert!(matches!(
        OrgScope::single(&pool).await,
        Err(StoreError::NoOrganisation)
    ));
    let created = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    assert_eq!(OrgScope::single(&pool).await.unwrap(), created);
    foreign_organisation(&pool).await;
    assert!(matches!(
        OrgScope::single(&pool).await,
        Err(StoreError::SeveralOrganisations)
    ));
    assert!(matches!(
        store::ensure_single_organisation(&pool, "Own", "own").await,
        Err(StoreError::SeveralOrganisations)
    ));
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn concurrent_ensure_creates_one_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let wide = database.wide_pool(8).await;
    let mut tasks = Vec::new();
    for index in 0..8 {
        let wide = wide.clone();
        tasks.push(tokio::spawn(async move {
            store::ensure_single_organisation(
                &wide,
                &format!("Org {index}"),
                &format!("org-{index}"),
            )
            .await
            .unwrap()
        }));
    }
    let mut scopes = Vec::new();
    for task in tasks {
        scopes.push(task.await.unwrap());
    }
    assert!(scopes.iter().all(|scope| *scope == scopes[0]));
    let count: i64 = sqlx::query_scalar("select count(*) from organisation")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    wide.close().await;
    pool.close().await;
    database.drop_database().await;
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
    let details = devices::DeviceDetails::default();
    not_found!(devices::update_details(p, s, f.device, f.user, &details).await);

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

fn sip_server(domain: &str) -> SipServer {
    serde_json::from_value(json!({"id": "", "domain": domain})).unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn foreign_keys_reject_links_across_organisations() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let f = foreign_organisation(&pool).await;
    let cross_links: [(&str, Vec<Uuid>); 3] = [
        (
            "insert into policy (id, org_id, scope, scope_id) values ($1, $2, 'user', $3)",
            vec![Uuid::now_v7(), scope.org_id(), f.user],
        ),
        (
            "insert into group_member (org_id, group_id, user_id) values ($1, $2, $3)",
            vec![scope.org_id(), f.group, own_user.id],
        ),
        (
            "insert into session (id, org_id, user_id, device_id, client_id, expires_at) \
             values ($1, $2, $3, $4, 'hail-desktop', now() + interval '1 day')",
            vec![Uuid::now_v7(), scope.org_id(), own_user.id, f.device],
        ),
    ];
    for (sql, ids) in cross_links {
        let mut query = sqlx::query(sql);
        for id in ids {
            query = query.bind(id);
        }
        let error = query.execute(&pool).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23503"),
            "{sql}"
        );
    }
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn every_organisation_owned_table_is_bound_to_its_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let unbound: Vec<String> = sqlx::query_scalar(
        "select c.relname::text from pg_class c join pg_namespace n on n.oid = c.relnamespace \
         where n.nspname = 'public' and c.relkind = 'r' \
         and c.relname not in ('organisation', 'hail_meta', '_sqlx_migrations') \
         and not exists (select 1 from pg_constraint k join pg_attribute a \
           on a.attrelid = k.conrelid and a.attnum = k.conkey[1] \
           where k.conrelid = c.oid and k.contype = 'f' and k.confrelid = 'organisation'::regclass \
           and array_length(k.conkey, 1) = 1 and a.attname = 'org_id' and a.attnotnull) \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(unbound.is_empty(), "tables without org_id: {unbound:?}");

    let unscoped: Vec<String> = sqlx::query_scalar(
        "select k.conname::text from pg_constraint k \
         where k.contype = 'f' and k.connamespace = 'public'::regnamespace \
         and k.confrelid <> 'organisation'::regclass \
         and not exists (select 1 from unnest(k.conkey) with ordinality as l(attnum, pos) \
           join unnest(k.confkey) with ordinality as r(attnum, pos) using (pos) \
           join pg_attribute la on la.attrelid = k.conrelid and la.attnum = l.attnum \
           join pg_attribute ra on ra.attrelid = k.confrelid and ra.attnum = r.attnum \
           where la.attname = 'org_id' and ra.attname = 'org_id') \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        unscoped.is_empty(),
        "foreign keys without org_id: {unscoped:?}"
    );

    let tables: Vec<String> = sqlx::query_scalar(
        "select relname::text from pg_class where relnamespace = 'public'::regnamespace \
         and relkind = 'r' and relname not in ('organisation', 'hail_meta', '_sqlx_migrations') \
         order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut owned: Vec<&str> = OWNED_TABLES.to_vec();
    owned.sort();
    assert_eq!(
        tables, owned,
        "the isolation fingerprint must cover every table"
    );
    pool.close().await;
    database.drop_database().await;
}
