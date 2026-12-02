mod common;
mod profile_support;
mod tokens_support;

use axum::http::{StatusCode, header};
use hail_proto::profile::{CredentialMode, ManualAccounts, Recording};
use hail_server::store::policies::PolicyScope;
use hail_server::store::{sessions, users};
use profile_support::*;
use serde_json::json;
use tokens_support::{Harness, assert_invalid_token, send};
use uuid::Uuid;

const NO_CACHE: &str = "private, no-cache";

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_empty_user_gets_the_organisation_policy_and_no_accounts() {
    let h = Harness::new(4).await;
    policy(
        &h,
        PolicyScope::Org,
        json!({"recording": "on_demand", "offline_grace_days": 5}),
        &[],
    )
    .await;
    let ada = h.user("ada@own.test").await;
    let access = h.sign_in(ada, None).await.access;
    let reply = get(&h, &access).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(reply.headers[header::CACHE_CONTROL], NO_CACHE);
    let tag = etag(&reply);
    assert!(tag.starts_with('"') && !tag.starts_with("W/"));
    assert_eq!(reply.body["accounts"], json!([]));
    let profile = parse(&reply);
    assert_eq!(profile.schema_version, 1);
    assert_eq!(profile.organisation.name, "Own");
    assert_eq!(profile.policy.recording, Some(Recording::OnDemand));
    assert_eq!(profile.policy.offline_grace_days, Some(5));
    assert_eq!(profile.policy.manual_accounts, Some(ManualAccounts::Allow));
    assert!(profile.accounts.is_empty());
    assert_eq!(etag(&get(&h, &access).await), tag);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn direct_and_group_assignments_are_ordered_and_deduplicated() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let team = group(&h, "team", &[ada]).await;
    let other = group(&h, "other", &[]).await;
    let pbx = server(&h, "pbx.example").await;
    let first = account(&h, pbx, "sip:1@pbx.example").await;
    let second = account(&h, pbx, "sip:2@pbx.example").await;
    let third = account(&h, pbx, "sip:3@pbx.example").await;
    let hidden = account(&h, pbx, "sip:4@pbx.example").await;
    assign_group(&h, first, team, 1).await;
    assign_user(&h, first, ada, 9).await;
    assign_group(&h, second, team, 2).await;
    assign_user(&h, third, ada, 3).await;
    assign_group(&h, hidden, other, 0).await;
    let access = h.sign_in(ada, None).await.access;

    let profile = parse(&get(&h, &access).await);
    assert_eq!(
        account_ids(&profile),
        vec![second.to_string(), third.to_string(), first.to_string()]
    );
    let line = profile.accounts[0].parsed().unwrap();
    assert_eq!(line.aor, "sip:2@pbx.example");
    assert_eq!(line.auth_user.as_deref(), Some("auth-sip:2@pbx.example"));
    assert_eq!(line.credential_mode, CredentialMode::Static);
    assert!(line.requires.is_empty() && line.edge.is_none());
    assert_eq!(line.sip_server.domain, "pbx.example");
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_etag_follows_assignments_policies_and_accounts() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let pbx = server(&h, "pbx.example").await;
    let line = account(&h, pbx, "sip:1@pbx.example").await;
    let access = h.sign_in(ada, None).await.access;
    let empty = etag(&get(&h, &access).await);

    let assignment = assign_user(&h, line, ada, 1).await;
    let assigned = etag(&get(&h, &access).await);
    assert_ne!(assigned, empty);

    policy(&h, PolicyScope::Org, json!({"recording": "always"}), &[]).await;
    let with_policy = etag(&get(&h, &access).await);
    assert_ne!(with_policy, assigned);

    sqlx::query("update sip_account set aor = 'sip:9@pbx.example' where id = $1")
        .bind(line)
        .execute(&h.pool)
        .await
        .unwrap();
    let renamed = etag(&get(&h, &access).await);
    assert_ne!(renamed, with_policy);

    hail_server::store::assignments::unassign(&h.pool, &h.scope, assignment)
        .await
        .unwrap();
    let emptied = get(&h, &access).await;
    assert_ne!(etag(&emptied), renamed);
    assert_eq!(emptied.body["accounts"], json!([]));
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn conditional_requests_answer_304_until_something_changes() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let access = h.sign_in(ada, None).await.access;
    let first = get(&h, &access).await;
    let tag = etag(&first);

    for value in [
        tag.clone(),
        "*".to_owned(),
        format!("W/{tag}"),
        format!("\"x\", {tag}"),
    ] {
        let reply = fetch(&h, "GET", &access, &[("If-None-Match", &value)]).await;
        assert_eq!(reply.status, StatusCode::NOT_MODIFIED, "{value}");
        assert!(reply.raw().is_empty());
        assert_eq!(etag(&reply), tag);
        assert_eq!(reply.headers[header::CACHE_CONTROL], NO_CACHE);
    }
    let stale = fetch(&h, "GET", &access, &[("If-None-Match", "\"stale\"")]).await;
    assert_eq!(stale.status, StatusCode::OK);
    assert!(stale.raw() == first.raw(), "the bodies differ");

    policy(
        &h,
        PolicyScope::User(ada),
        json!({"recording": "always"}),
        &[],
    )
    .await;
    let changed = fetch(&h, "GET", &access, &[("If-None-Match", &tag)]).await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_ne!(etag(&changed), tag);

    let pbx = server(&h, "pbx.example").await;
    let line = account(&h, pbx, "sip:1@pbx.example").await;
    assign_user(&h, line, ada, 1).await;
    let new_tag = etag(&changed);
    let with_account = fetch(&h, "GET", &access, &[("If-None-Match", &new_tag)]).await;
    assert_eq!(with_account.status, StatusCode::OK);

    let head = fetch(&h, "HEAD", &access, &[]).await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(head.raw().is_empty());
    assert_eq!(etag(&head), etag(&with_account));
    let tag = etag(&head);
    let head_304 = fetch(&h, "HEAD", &access, &[("If-None-Match", &tag)]).await;
    assert_eq!(head_304.status, StatusCode::NOT_MODIFIED);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn locked_keys_hold_from_the_top_down_through_the_database() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let team = group(&h, "team", &[ada]).await;
    policy(
        &h,
        PolicyScope::Org,
        json!({"srtp_required": true, "recording": "off", "offline_grace_days": 7}),
        &["srtp_required"],
    )
    .await;
    policy(
        &h,
        PolicyScope::Group(team),
        json!({"srtp_required": false, "recording": "on_demand", "offline_grace_days": 3}),
        &["recording"],
    )
    .await;
    policy(
        &h,
        PolicyScope::User(ada),
        json!({"srtp_required": false, "recording": "always", "offline_grace_days": 1}),
        &[],
    )
    .await;
    let access = h.sign_in(ada, None).await.access;
    let profile = parse(&get(&h, &access).await);
    assert_eq!(profile.policy.srtp_required, Some(true));
    assert_eq!(profile.policy.recording, Some(Recording::OnDemand));
    assert_eq!(profile.policy.offline_grace_days, Some(1));
    assert_eq!(profile.policy.locked, vec!["recording", "srtp_required"]);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disabled_users_and_revoked_sessions_get_401() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    let ada_in = h.sign_in(ada, None).await;
    let bob_in = h.sign_in(bob, None).await;
    assert_eq!(get(&h, &ada_in.access).await.status, StatusCode::OK);
    assert_eq!(get(&h, &bob_in.access).await.status, StatusCode::OK);

    users::disable(&h.pool, &h.scope, ada).await.unwrap();
    assert_invalid_token(&get(&h, &ada_in.access).await);

    let session: Uuid = sqlx::query_scalar("select id from session where device_id = $1")
        .bind(Uuid::parse_str(bob_in.device_id.as_deref().unwrap()).unwrap())
        .fetch_one(&h.pool)
        .await
        .unwrap();
    sessions::revoke(&h.pool, &h.scope, session).await.unwrap();
    assert_invalid_token(&get(&h, &bob_in.access).await);

    let anonymous = send(
        &h.router,
        axum::http::Request::get(PROFILE)
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        anonymous.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn codecs_merge_by_context_and_locks_follow_the_context() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    policy(
        &h,
        PolicyScope::Org,
        json!({"codecs": {
            "mobile_cellular": {"audio": ["opus", "pcmu"]},
            "mobile_wifi": {"audio": ["opus"]}
        }}),
        &["codecs.mobile_cellular"],
    )
    .await;
    policy(
        &h,
        PolicyScope::User(ada),
        json!({"codecs": {
            "desktop": {"audio": ["g722"]},
            "mobile_cellular": {"audio": ["pcma"]}
        }}),
        &[],
    )
    .await;
    let access = h.sign_in(ada, None).await.access;
    let reply = get(&h, &access).await;
    assert_eq!(
        reply.body["policy"]["codecs"]["mobile_cellular"]["audio"],
        json!(["opus", "pcmu"])
    );
    assert_eq!(
        reply.body["policy"]["codecs"]["mobile_wifi"]["audio"],
        json!(["opus"])
    );
    assert_eq!(
        reply.body["policy"]["codecs"]["desktop"]["audio"],
        json!(["g722"])
    );
    assert_eq!(
        reply.body["policy"]["locked"],
        json!(["codecs.mobile_cellular"])
    );
    h.finish().await;
}
