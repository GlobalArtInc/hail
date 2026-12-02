mod common;
mod tokens_support;

use std::process::Command;
use std::sync::Arc;

use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::secrets::{KEK_B, store};
use hail_server::store::signing_keys::{self, SigningKeyStatus};
use hail_server::tokens::jwt::Rejection;
use hail_server::tokens::keys::RETIRED_KEY_GRACE;
use hail_server::tokens::{AccessError, AccessRejection, ManualClock, TokenService};
use ring::rand::SystemRandom;
use ring::signature::Ed25519KeyPair;
use time::Duration;
use tokens_support::{DESKTOP_CLIENT, Harness, count, issued, secret_store, settings};

const SIGNING_SECRETS: &str = "select count(*) from secret where purpose = 'signing_key'";

fn kid_of(token: &str) -> String {
    let header = token.split('.').next().unwrap();
    let header: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).unwrap()).unwrap();
    header["kid"].as_str().unwrap().to_owned()
}

fn rejection(result: Result<impl Sized, AccessError>) -> AccessRejection {
    match result {
        Err(AccessError::Rejected(rejection)) => rejection,
        Err(AccessError::Failed(error)) => panic!("unexpected failure: {error}"),
        Ok(_) => panic!("token accepted"),
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn tokens_of_a_retired_key_verify_until_the_key_is_removed() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let before = harness.sign_in(ada, None).await;
    let old_kid = kid_of(&before.access);

    let rotation = harness.tokens.rotate_signing_key().await.unwrap();
    assert_eq!(rotation.previous_kid.as_deref(), Some(old_kid.as_str()));
    assert_eq!(harness.device(&before.access).await.status, StatusCode::OK);
    let after = issued(&harness.refresh(&before.refresh).await);
    assert_eq!(kid_of(&after.access), rotation.kid);

    harness
        .clock
        .advance(harness.tokens.settings().access_ttl + Duration::seconds(31));
    assert_eq!(
        rejection(harness.tokens.verify_access_token(&before.access).await),
        AccessRejection::Token(Rejection::Expired)
    );
    harness.clock.advance(RETIRED_KEY_GRACE);
    assert_eq!(
        rejection(harness.tokens.verify_access_token(&before.access).await),
        AccessRejection::Token(Rejection::UnknownKey)
    );
    let cleanup = harness.tokens.clean_up().await.unwrap();
    assert!(cleanup.ran);
    assert_eq!(cleanup.keys, 1);
    let keys = signing_keys::list(&harness.pool, &harness.scope)
        .await
        .unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].kid, rotation.kid);
    assert_eq!(count(&harness.pool, SIGNING_SECRETS).await, 1);

    let fresh = harness.sign_in(ada, None).await;
    assert_eq!(kid_of(&fresh.access), rotation.kid);
    assert_eq!(harness.device(&fresh.access).await.status, StatusCode::OK);
    let audit = harness.audit_text().await;
    assert_eq!(audit.matches("signing_key_rotated").count(), 2, "{audit}");
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_servers_on_an_empty_table_create_exactly_one_active_key() {
    let harness = Harness::new(4).await;
    let shared = secret_store(&harness.pool);
    for _ in 0..5 {
        sqlx::query("delete from signing_key")
            .execute(&harness.pool)
            .await
            .unwrap();
        sqlx::query("delete from secret where purpose = 'signing_key'")
            .execute(&harness.pool)
            .await
            .unwrap();
        let services: Vec<TokenService> = (0..2)
            .map(|_| {
                TokenService::new(
                    harness.pool.clone(),
                    settings(),
                    Arc::new(ManualClock::starting_now()),
                    shared.clone(),
                )
                .unwrap()
            })
            .collect();
        let (first, second) = tokio::join!(services[0].prepare(), services[1].prepare());
        first.unwrap();
        second.unwrap();
        let keys = signing_keys::list(&harness.pool, &harness.scope)
            .await
            .unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].status, SigningKeyStatus::Active);
        assert_eq!(count(&harness.pool, SIGNING_SECRETS).await, 1);
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn keys_rotate_when_due_or_when_the_cli_asks() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let first = harness.sign_in(ada, None).await;
    let first_kid = kid_of(&first.access);

    harness.tokens.maintain().await.unwrap();
    let active = signing_keys::active(&harness.pool, &harness.scope)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(active.kid, first_kid);

    harness
        .clock
        .advance(harness.tokens.settings().signing_key_rotation);
    harness.tokens.maintain().await.unwrap();
    let scheduled = signing_keys::active(&harness.pool, &harness.scope)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(scheduled.kid, first_kid);

    let output = Command::new(env!("CARGO_BIN_EXE_hail-server"))
        .args(["tokens", "rotate-key"])
        .env_clear()
        .env("HAIL_DATABASE_URL", &harness.database.url)
        .env("HAIL_LOG_LEVEL", "warn")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains(&scheduled.kid));
    harness.clock.advance(Duration::seconds(1));
    harness.tokens.maintain().await.unwrap();
    let requested = signing_keys::active(&harness.pool, &harness.scope)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(requested.kid, scheduled.kid);
    let second = harness.sign_in(ada, None).await;
    assert_eq!(kid_of(&second.access), requested.kid);
    assert_eq!(
        harness.device(&second.access).await.status,
        StatusCode::OK,
        "{DESKTOP_CLIENT}"
    );
    let audit = harness.audit_text().await;
    assert!(
        audit.contains("cli signing_key_rotation_requested"),
        "{audit}"
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_server_without_the_private_key_refuses_to_issue_but_still_verifies() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    let stranger = TokenService::new(
        harness.pool.clone(),
        settings(),
        Arc::new(ManualClock::starting_now()),
        Arc::new(store(&harness.pool, KEK_B, &[])),
    )
    .unwrap();
    let error = stranger.prepare().await.unwrap_err().to_string();
    assert!(error.contains("cannot read the private part"), "{error}");
    stranger
        .verify_access_token(&signed_in.access)
        .await
        .unwrap();
    let (code, verifier) = harness.code(ada, "hail-desktop", None, None).await;
    let grant = hail_proto::auth::AuthorizationCodeGrant {
        client_id: hail_proto::auth::ClientId::Desktop,
        code,
        code_verifier: hail_proto::Secret::new(verifier),
        redirect_uri: None,
    };
    let info = hail_proto::client::ClientInfo::parse(DESKTOP_CLIENT).unwrap();
    assert!(matches!(
        stranger.exchange_code(&grant, Some(&info)).await,
        Err(hail_server::tokens::GrantError::Failed(_))
    ));
    let retry = harness
        .exchange(
            &grant.code,
            grant.code_verifier.expose(),
            Some(DESKTOP_CLIENT),
        )
        .await;
    assert_eq!(retry.status, StatusCode::OK, "{}", retry.summary());
    harness.finish().await;
}

fn forge(kid: &str, payload: &str) -> String {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let header = URL_SAFE_NO_PAD
        .encode(serde_json::json!({"alg": "EdDSA", "typ": "at+jwt", "kid": kid}).to_string());
    let input = format!("{header}.{payload}");
    let signature = URL_SAFE_NO_PAD.encode(pair.sign(input.as_bytes()));
    format!("{input}.{signature}")
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn tokens_signed_by_a_foreign_key_are_rejected_whatever_their_kid() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let signed_in = harness.sign_in(ada, None).await;
    let payload = signed_in.access.split('.').nth(1).unwrap();
    let own_kid = kid_of(&signed_in.access);

    let same_kid = forge(&own_kid, payload);
    assert_eq!(
        rejection(harness.tokens.verify_access_token(&same_kid).await),
        AccessRejection::Token(Rejection::Signature)
    );
    let foreign_kid = forge(&"Q".repeat(43), payload);
    assert_eq!(
        rejection(harness.tokens.verify_access_token(&foreign_kid).await),
        AccessRejection::Token(Rejection::UnknownKey)
    );
    for forged in [same_kid, foreign_kid] {
        let reply = harness.device(&forged).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        harness.device(&signed_in.access).await.status,
        StatusCode::OK
    );
    harness.finish().await;
}

fn rotate_key(harness: &Harness, flags: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hail-server"))
        .args(["tokens", "rotate-key"])
        .args(flags)
        .env_clear()
        .env("HAIL_DATABASE_URL", &harness.database.url)
        .env("HAIL_SECRETS_KEK", common::secrets::KEK_A)
        .env("HAIL_LOG_LEVEL", "warn")
        .output()
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn purging_old_keys_needs_confirmation_and_refuses_every_earlier_token() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let before = harness.sign_in(ada, None).await;
    harness.tokens.rotate_signing_key().await.unwrap();
    let unconfirmed = rotate_key(&harness, &["--purge-old"]);
    assert!(!unconfirmed.status.success());
    assert!(String::from_utf8_lossy(&unconfirmed.stderr).contains("--yes"));
    assert_eq!(
        count(&harness.pool, "select count(*) from signing_key").await,
        2
    );

    let purged = rotate_key(&harness, &["--purge-old", "--yes"]);
    assert!(purged.status.success(), "{purged:?}");
    let keys = signing_keys::list(&harness.pool, &harness.scope)
        .await
        .unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(count(&harness.pool, SIGNING_SECRETS).await, 1);
    assert!(String::from_utf8_lossy(&purged.stdout).contains(&keys[0].kid));

    let fresh = TokenService::new(
        harness.pool.clone(),
        settings(),
        Arc::new(ManualClock::starting_now()),
        secret_store(&harness.pool),
    )
    .unwrap();
    assert_eq!(
        rejection(fresh.verify_access_token(&before.access).await),
        AccessRejection::Token(Rejection::UnknownKey)
    );
    fresh.prepare().await.unwrap();
    assert!(
        harness
            .audit_text()
            .await
            .contains("cli signing_keys_purged")
    );
    harness.finish().await;
}
