#![allow(dead_code)]

use axum::body::Body;
use axum::http::{Request, header};
use hail_proto::profile::{CredentialMode, Profile, SipServer};
use hail_server::store::assignments::{self, AssignmentTarget};
use hail_server::store::groups::{self, GroupSource};
use hail_server::store::policies::{self, PolicyScope};
use hail_server::store::sip_accounts::{self, SipAccountFields};
use hail_server::store::sip_servers;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::tokens_support::{DESKTOP_CLIENT, Harness, Reply, send};

pub const PROFILE: &str = "/api/v1/me/profile";

pub async fn server(h: &Harness, domain: &str) -> Uuid {
    let server: SipServer = serde_json::from_value(json!({"id": "-", "domain": domain})).unwrap();
    sip_servers::create(&h.pool, &h.scope, &server)
        .await
        .unwrap()
        .id
}

pub async fn set_server_settings(h: &Harness, server: Uuid, settings: Value) {
    sqlx::query("update sip_server set settings = $3 where org_id = $1 and id = $2")
        .bind(h.scope.org_id())
        .bind(server)
        .bind(settings)
        .execute(&h.pool)
        .await
        .unwrap();
}

pub async fn account_with(h: &Harness, server: Uuid, aor: &str, mode: CredentialMode) -> Uuid {
    let fields = SipAccountFields {
        sip_server_id: server,
        aor: aor.to_owned(),
        auth_user: Some(format!("auth-{aor}")),
        display_name: None,
        call_display: None,
        credential_mode: mode,
        unique_user_per_registration: false,
    };
    sip_accounts::create(&h.pool, &h.scope, &fields)
        .await
        .unwrap()
        .id
}

pub async fn account(h: &Harness, server: Uuid, aor: &str) -> Uuid {
    account_with(h, server, aor, CredentialMode::Static).await
}

pub async fn assign_user(h: &Harness, account: Uuid, user: Uuid, position: i32) -> Uuid {
    assignments::assign(
        &h.pool,
        &h.scope,
        account,
        AssignmentTarget::User(user),
        position,
    )
    .await
    .unwrap()
    .id
}

pub async fn assign_group(h: &Harness, account: Uuid, group: Uuid, position: i32) -> Uuid {
    assignments::assign(
        &h.pool,
        &h.scope,
        account,
        AssignmentTarget::Group(group),
        position,
    )
    .await
    .unwrap()
    .id
}

pub async fn group(h: &Harness, name: &str, members: &[Uuid]) -> Uuid {
    let group = groups::create(&h.pool, &h.scope, name, GroupSource::Local)
        .await
        .unwrap();
    for member in members {
        groups::add_member(&h.pool, &h.scope, group.id, *member)
            .await
            .unwrap();
    }
    group.id
}

pub async fn policy(h: &Harness, scope: PolicyScope, settings: Value, locked: &[&str]) {
    let locked: Vec<String> = locked.iter().map(|key| (*key).to_owned()).collect();
    policies::upsert(&h.pool, &h.scope, scope, &settings, &locked)
        .await
        .unwrap();
}

pub async fn fetch(h: &Harness, method: &str, access: &str, extra: &[(&str, &str)]) -> Reply {
    let mut builder = Request::builder()
        .method(method)
        .uri(PROFILE)
        .header(header::AUTHORIZATION, format!("Bearer {access}"))
        .header("Hail-Client", DESKTOP_CLIENT);
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    send(&h.router, builder.body(Body::empty()).unwrap()).await
}

pub async fn get(h: &Harness, access: &str) -> Reply {
    fetch(h, "GET", access, &[]).await
}

pub fn etag(reply: &Reply) -> String {
    reply.headers[header::ETAG].to_str().unwrap().to_owned()
}

pub fn parse(reply: &Reply) -> Profile {
    serde_json::from_str(&reply.text).unwrap()
}

pub fn account_ids(profile: &Profile) -> Vec<String> {
    profile
        .accounts
        .iter()
        .map(|entry| entry.parsed().unwrap().id.clone())
        .collect()
}
