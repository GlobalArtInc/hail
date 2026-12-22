mod common;
mod profile_support;
mod tokens_support;

use std::time::{Duration, Instant};

use axum::http::StatusCode;
use hail_proto::capabilities::Capability;
use hail_proto::profile::{AccountState, CredentialMode};
use hail_proto::tolerant::UpdateReason;
use hail_server::profile;
use hail_server::store::avatars::Sources;
use hail_server::store::policies::PolicyScope;
use hail_server::store::sip_accounts;
use hail_server::store::users::{self, NewUser, UserChanges};
use profile_support::*;
use serde_json::{Value, json};
use tokens_support::Harness;
use uuid::Uuid;

fn forbidden_in(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if ["secret_ref", "password", "secret", "credential_ref"].contains(&key.as_str()) {
                    found.push(key.clone());
                }
                forbidden_in(inner, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| forbidden_in(item, found)),
        _ => {}
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_profile_never_carries_secrets_or_unknown_fields() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let pbx = server(&h, "pbx.example").await;
    set_server_settings(
        &h,
        pbx,
        json!({
            "transport": "tls",
            "nat": {"mode": "stun", "urls": ["stun:stun.example"], "credential_ref": "ref-nat-7f3a"},
            "password": "pbx-pass-91c2",
            "secret_ref": "ref-server-55aa"
        }),
    )
    .await;
    let line = account(&h, pbx, "sip:1@pbx.example").await;
    sip_accounts::set_secret_ref(&h.pool, &h.scope, line, Some("ref-account-3d9e"))
        .await
        .unwrap();
    assign_user(&h, line, ada, 1).await;
    policy(
        &h,
        PolicyScope::Org,
        json!({"password": "policy-pass-1b", "secret_ref": "ref-policy"}),
        &[],
    )
    .await;
    let access = h.sign_in(ada, None).await.access;
    let reply = get(&h, &access).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());

    let mut found = Vec::new();
    forbidden_in(&reply.body, &mut found);
    assert!(found.is_empty(), "{found:?}");
    for planted in [
        "ref-nat-7f3a",
        "pbx-pass-91c2",
        "ref-server-55aa",
        "ref-account-3d9e",
        "policy-pass-1b",
        "ref-policy",
    ] {
        assert!(!reply.raw().contains(planted), "{planted}");
    }
    let reencoded = serde_json::to_value(parse(&reply)).unwrap();
    assert_eq!(reencoded, reply.body);
    assert_eq!(reply.body["accounts"][0]["sip_server"]["transport"], "tls");
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn another_organisation_never_reaches_the_profile() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let pbx = server(&h, "pbx.example").await;
    let own = account(&h, pbx, "sip:1@pbx.example").await;
    assign_user(&h, own, ada, 1).await;
    policy(&h, PolicyScope::Org, json!({"recording": "off"}), &[]).await;
    let access = h.sign_in(ada, None).await.access;
    let before = get(&h, &access).await;

    let (org, user, group, server_id, account_id) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    let statements = [
        "insert into organisation (id, name, slug) values ($1, 'Other', 'other')",
        "insert into app_user (id, org_id, email) values ($2, $1, 'bob@other.test')",
        "insert into app_group (id, org_id, name) values ($3, $1, 'staff')",
        "insert into group_member (org_id, group_id, user_id) values ($1, $3, $2)",
        "insert into sip_server (id, org_id, domain) values ($4, $1, 'pbx.other.test')",
        "insert into sip_account (id, org_id, sip_server_id, aor) values ($5, $1, $4, 'sip:9@pbx.other.test')",
        "insert into assignment (id, org_id, account_id, user_id, position) values (gen_random_uuid(), $1, $5, $2, 0)",
        "insert into policy (id, org_id, scope, settings) values (gen_random_uuid(), $1, 'org', '{\"recording\": \"always\"}')",
        "insert into policy (id, org_id, scope, scope_id, settings) values (gen_random_uuid(), $1, 'group', $3, '{\"recording\": \"always\"}')",
    ];
    for statement in statements {
        sqlx::query(statement)
            .bind(org)
            .bind(user)
            .bind(group)
            .bind(server_id)
            .bind(account_id)
            .execute(&h.pool)
            .await
            .unwrap();
    }

    let after = get(&h, &access).await;
    assert!(after.raw() == before.raw(), "the bodies differ");
    assert!(!after.raw().contains("other"));
    assert_eq!(
        parse(&after).policy.recording,
        Some(hail_proto::profile::Recording::Off)
    );
    let foreign = profile::load(&h.pool, &h.scope, user, Sources::Uploads)
        .await
        .unwrap();
    assert!(foreign.is_none());
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_user_who_turns_inactive_after_authentication_gets_no_profile() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    assert!(
        profile::load(&h.pool, &h.scope, ada, Sources::Uploads)
            .await
            .unwrap()
            .is_some()
    );
    sqlx::query("update app_user set status = 'disabled' where id = $1")
        .bind(ada)
        .execute(&h.pool)
        .await
        .unwrap();
    assert!(
        profile::load(&h.pool, &h.scope, ada, Sources::Uploads)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        profile::load(&h.pool, &h.scope, Uuid::now_v7(), Sources::Uploads)
            .await
            .unwrap()
            .is_none()
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn broken_accounts_stay_as_needs_update_and_the_etag_is_stable() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let good = server(&h, "pbx.example").await;
    let bad = server(&h, "old.example").await;
    set_server_settings(
        &h,
        bad,
        json!({"transport": "quic", "password": "pbx-pass-77"}),
    )
    .await;
    let kept = account(&h, good, "sip:1@pbx.example").await;
    let broken = account(&h, bad, "sip:2@old.example").await;
    let edge = account_with(&h, good, "sip:3@pbx.example", CredentialMode::Edge).await;
    for (position, id) in [(1, kept), (2, broken), (3, edge)] {
        assign_user(&h, id, ada, position).await;
    }
    let access = h.sign_in(ada, None).await.access;
    let reply = get(&h, &access).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(!reply.raw().contains("quic") && !reply.raw().contains("pbx-pass-77"));
    assert_eq!(etag(&get(&h, &access).await), etag(&reply));

    let profile = parse(&reply);
    assert_eq!(profile.accounts.len(), 3);
    let states = profile.account_states(&[Capability::Edge]);
    assert!(matches!(states[0], AccountState::Ready(_)));
    for (state, id, reason) in [
        (
            &states[1],
            broken,
            UpdateReason::InvalidField { path: "aor" },
        ),
        (&states[2], edge, UpdateReason::EdgeMismatch),
    ] {
        match state {
            AccountState::NeedsUpdate(update) => {
                assert_eq!(update.id.as_deref(), Some(id.to_string().as_str()));
                assert_eq!(update.reason, reason);
                assert!(update.label.is_some());
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        reply.body["accounts"][1],
        json!({"id": broken.to_string(), "label": "old.example"})
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_profile_parses_with_client_types_and_flags_unsupported_accounts() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let plain = server(&h, "pbx.example").await;
    let ice = server(&h, "ice.example").await;
    set_server_settings(&h, ice, json!({"nat": {"mode": "ice"}})).await;
    let first = account(&h, plain, "sip:1@pbx.example").await;
    let second = account(&h, ice, "sip:2@ice.example").await;
    let edge = account_with(&h, plain, "sip:3@pbx.example", CredentialMode::Edge).await;
    for (position, id) in [(1, first), (2, second), (3, edge)] {
        assign_user(&h, id, ada, position).await;
    }
    let access = h.sign_in(ada, None).await.access;
    let reply = get(&h, &access).await;
    let profile = parse(&reply);
    assert_eq!(profile.accounts.len(), 3);
    assert_eq!(profile.accounts[0].parsed().unwrap().id, first.to_string());
    assert_eq!(profile.accounts[1].parsed().unwrap().id, second.to_string());
    assert_eq!(
        profile.accounts[2].needs_update().unwrap().id.as_deref(),
        Some(edge.to_string().as_str())
    );

    let plain_client = profile.account_states(&[]);
    assert!(matches!(plain_client[0], AccountState::Ready(_)));
    match &plain_client[1] {
        AccountState::NeedsUpdate(update) => assert_eq!(
            update.reason,
            UpdateReason::UnsupportedRequires {
                tokens: vec![Capability::Ice]
            }
        ),
        other => panic!("{other:?}"),
    }
    let ice_client = profile.account_states(&[Capability::Ice]);
    assert!(matches!(ice_client[0], AccountState::Ready(_)));
    assert!(matches!(ice_client[1], AccountState::Ready(_)));
    assert!(matches!(ice_client[2], AccountState::NeedsUpdate(_)));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_large_profile_builds_quickly() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let pbx = server(&h, "pbx.example").await;
    let mut groups = Vec::new();
    for index in 0..50 {
        let id = group(&h, &format!("group-{index:02}"), &[ada]).await;
        policy(
            &h,
            PolicyScope::Group(id),
            json!({"offline_grace_days": index, "key": index}),
            &[],
        )
        .await;
        groups.push(id);
    }
    for index in 0..200 {
        let id = account(&h, pbx, &format!("sip:{index}@pbx.example")).await;
        assign_group(&h, id, groups[index % 50], index as i32).await;
    }
    let access = h.sign_in(ada, None).await.access;
    let started = Instant::now();
    let reply = get(&h, &access).await;
    let elapsed = started.elapsed();
    assert_eq!(reply.status, StatusCode::OK);
    let profile = parse(&reply);
    assert_eq!(profile.accounts.len(), 200);
    assert_eq!(profile.policy.offline_grace_days, Some(49));
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    h.finish().await;
}

fn named(email: &str, name: Option<&str>) -> NewUser {
    NewUser {
        email: email.to_owned(),
        display_name: name.map(str::to_owned),
        attributes: json!({"team": "private"}),
        must_change_password: false,
        dev_seeded: false,
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_profile_carries_only_the_signed_in_users_name_and_email_and_its_etag_follows_them() {
    let h = Harness::new(4).await;
    let ada = users::create(
        &h.pool,
        &h.scope,
        &named("ada@own.test", Some("Ada Lovelace")),
    )
    .await
    .unwrap()
    .id;
    let bob = users::create(&h.pool, &h.scope, &named("bob@own.test", None))
        .await
        .unwrap()
        .id;
    let ada_access = h.sign_in(ada, None).await.access;
    let bob_access = h.sign_in(bob, None).await.access;

    let first = get(&h, &ada_access).await;
    assert_eq!(
        first.body["user"],
        json!({"display_name": "Ada Lovelace", "email": "ada@own.test", "id": ada.to_string()})
    );
    assert!(!first.raw().contains("bob@own.test"));
    assert!(!first.raw().contains("private"));
    let bob_first = get(&h, &bob_access).await;
    assert_eq!(
        bob_first.body["user"],
        json!({"display_name": "", "email": "bob@own.test", "id": bob.to_string()})
    );
    assert!(!bob_first.raw().contains("Ada"));
    assert_ne!(etag(&first), etag(&bob_first));
    assert_eq!(etag(&first), etag(&get(&h, &ada_access).await));

    let mut changes = UserChanges {
        email: "ada@own.test".to_owned(),
        display_name: Some("Ada King".to_owned()),
        attributes: json!({"team": "private"}),
        must_change_password: false,
    };
    users::update(&h.pool, &h.scope, ada, &changes)
        .await
        .unwrap();
    let renamed = get(&h, &ada_access).await;
    assert_eq!(renamed.body["user"]["display_name"], "Ada King");
    assert_ne!(etag(&first), etag(&renamed));
    let stale = fetch(&h, "GET", &ada_access, &[("If-None-Match", &etag(&first))]).await;
    assert_eq!(stale.status, StatusCode::OK);

    changes.email = "ada.king@own.test".to_owned();
    users::update(&h.pool, &h.scope, ada, &changes)
        .await
        .unwrap();
    let moved = get(&h, &ada_access).await;
    assert_eq!(moved.body["user"]["email"], "ada.king@own.test");
    assert_ne!(etag(&renamed), etag(&moved));
    h.finish().await;
}
