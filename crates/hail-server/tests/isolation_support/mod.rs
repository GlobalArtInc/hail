#![allow(dead_code)]

use hail_proto::profile::SipServer;
use hail_server::store::{self, OrgScope, users};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgPool};
use uuid::Uuid;

pub const FOREIGN_HASH: [u8; 32] = [9; 32];
pub const FOREIGN_CODE_HASH: [u8; 32] = [10; 32];
pub const FOREIGN_SIGNIN_HASH: [u8; 32] = [13; 32];
pub const FOREIGN_FAILURE_KEY: [u8; 32] = [14; 32];
pub const FOREIGN_NETWORK_KEY: [u8; 32] = [15; 32];

pub const OWNED_TABLES: [&str; 27] = [
    "admin_idempotency",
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
    "event_stream",
    "event",
    "user_avatar",
];

pub struct Foreign {
    pub org: Uuid,
    pub user: Uuid,
    pub group: Uuid,
    pub link: Uuid,
    pub server: Uuid,
    pub account: Uuid,
    pub assignment: Uuid,
    pub device: Uuid,
    pub session: Uuid,
    pub family: Uuid,
    pub code: Uuid,
    pub signin: Uuid,
}

pub async fn foreign_organisation(pool: &PgPool) -> Foreign {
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
        (
            "insert into event_stream (org_id, user_id, last_id) values ($1, $2, 1)",
            vec![f.org, f.user],
        ),
        (
            "insert into event (org_id, user_id, id, kind, session_id, device_id, created_at) \
             values ($1, $2, 1, 'session_revoked', $3, $4, now() - interval '400 days')",
            vec![f.org, f.user, f.session, f.device],
        ),
        (
            "insert into admin_idempotency (org_id, session_id, key, fingerprint, created_at, \
             expires_at) values ($1, $2, $2, decode(repeat('10', 32), 'hex'), \
             now() - interval '2 days', now() - interval '1 day')",
            vec![f.org, f.session],
        ),
        (
            "insert into user_avatar (org_id, user_id, source, image, version) \
             values ($1, $2, 'upload', decode('ffd8ffd9', 'hex'), 'h0000000000000009')",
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

pub async fn fingerprint(pool: &PgPool, org: Uuid) -> Vec<String> {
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

pub async fn own_organisation(pool: &PgPool) -> (OrgScope, users::User) {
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

pub fn sip_server(domain: &str) -> SipServer {
    serde_json::from_value(json!({"id": "", "domain": domain})).unwrap()
}
