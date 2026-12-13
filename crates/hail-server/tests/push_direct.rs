mod common;
mod tokens_support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hail_proto::keys::HpkePublicKey;
use hail_push::fake::{FakeAnswer, FakeApns};
use hail_push::{CallWake, Push};
use hail_server::api::CredentialsApi;
use hail_server::config::{CredentialsConfig, DirectPush, DiscoveryConfig, PushConfig};
use hail_server::discovery::DiscoveryState;
use hail_server::http::{self, AppState, Readiness};
use hail_server::metrics::Metrics;
use hail_server::oauth::OAuthState;
use hail_server::push::{self, Delivery};
use hail_server::store::StoreError;
use hail_server::store::devices;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use serde_json::{Value, json};
use tokens_support::{DESKTOP_CLIENT, Harness, ISSUER, api_request, limits, send};
use uuid::Uuid;

const TOKEN: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

fn direct_router(harness: &Harness) -> axum::Router {
    let mut config = DiscoveryConfig::new(ISSUER.parse().unwrap());
    config.direct_push = true;
    http::app_router_with(
        AppState {
            pool: harness.pool.clone(),
            metrics: Arc::new(Metrics::new().unwrap()),
            readiness: Arc::new(Readiness::new()),
            discovery: DiscoveryState::without_methods(config),
        },
        OAuthState::new(harness.tokens.clone(), limits(10_000, 100_000)),
        CredentialsApi::new(&CredentialsConfig::default()),
        true,
    )
}

fn registration(handle: &str) -> Value {
    json!({"push": {
        "handle": handle,
        "hpke_public_key": HpkePublicKey::from_bytes([7; 32]).to_string(),
        "hpke_suite": "x25519-sha256-chacha20poly1305",
    }})
}

fn write_key(dir: &Path) -> std::path::PathBuf {
    let pkcs8 =
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .unwrap();
    let path = dir.join("apns.p8");
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(pkcs8.as_ref())
    );
    std::fs::write(&path, pem).unwrap();
    path
}

async fn holds_push(harness: &Harness, device_id: Uuid) -> bool {
    devices::find(&harness.pool, &harness.scope, device_id)
        .await
        .unwrap()
        .unwrap()
        .push
        .is_some()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_apns_handle_registers_in_direct_mode_and_an_unregistered_token_clears_it() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let bob = harness.user("bob@own.test").await;
    let ada_session = harness.sign_in(ada, None).await;
    let bob_session = harness.sign_in(bob, None).await;
    let ada_device = Uuid::parse_str(ada_session.device_id.as_deref().unwrap()).unwrap();
    let bob_device = Uuid::parse_str(bob_session.device_id.as_deref().unwrap()).unwrap();
    let direct = direct_router(&harness);
    let handle = format!("apns:sandbox:{TOKEN}");
    let put = |router: &axum::Router, access: &str, body: Value| {
        let request = api_request("PUT", access, Some(DESKTOP_CLIENT), Some(body));
        let router = router.clone();
        async move { send(&router, request).await }
    };

    let refused = put(&harness.router, &ada_session.access, registration(&handle)).await;
    assert_eq!(
        refused.status,
        StatusCode::BAD_REQUEST,
        "{}",
        refused.summary()
    );
    let malformed = put(
        &direct,
        &ada_session.access,
        registration(&format!("apns:sandbox:{}", &TOKEN[2..])),
    )
    .await;
    assert_eq!(
        malformed.status,
        StatusCode::BAD_REQUEST,
        "{}",
        malformed.summary()
    );
    let accepted = put(&direct, &ada_session.access, registration(&handle)).await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.summary());
    assert_eq!(accepted.body["push_registered"], true);

    let taken = put(&direct, &bob_session.access, registration(&handle)).await;
    assert_eq!(taken.status, StatusCode::OK, "{}", taken.summary());
    assert!(holds_push(&harness, bob_device).await);
    assert!(!holds_push(&harness, ada_device).await);
    assert_eq!(
        harness.device(&ada_session.access).await.body["push_registered"],
        false
    );

    sqlx::query(
        "update device set push_handle = $1, hpke_public_key = $2, \
         hpke_suite = 'x25519-sha256-chacha20poly1305' where id = $3",
    )
    .bind(&handle)
    .bind([7_u8; 32].as_slice())
    .bind(ada_device)
    .execute(&harness.pool)
    .await
    .unwrap();
    assert!(holds_push(&harness, ada_device).await);

    let fake = FakeApns::start(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config = PushConfig::Direct(DirectPush {
        key_file: write_key(dir.path()),
        key_id: "ABC123DEFG".to_owned(),
        team_id: "TEAM456789".to_owned(),
        topic: "dev.globalart.hail".to_owned(),
        base_url: Some(fake.base_url()),
    });
    let sender = push::sender(&config).unwrap().unwrap();
    let account = Uuid::now_v7();
    let call = Push::Call(CallWake::new(account));
    let device = devices::find(&harness.pool, &harness.scope, bob_device)
        .await
        .unwrap()
        .unwrap();
    let deliver = || {
        push::deliver(
            &harness.pool,
            &harness.scope,
            &device,
            &call,
            sender.as_ref(),
            "cli",
        )
    };

    let sent = deliver().await.unwrap();
    assert!(matches!(sent, Delivery::Sent(_)), "{sent:?}");

    fake.queue(FakeAnswer::error(410, "Unregistered"));
    let Delivery::Failed { error, cleared } = deliver().await.unwrap() else {
        panic!("the push did not fail");
    };
    assert!(cleared);
    assert!(error.invalidates_handle());
    assert!(!holds_push(&harness, bob_device).await);
    assert!(!holds_push(&harness, ada_device).await);
    assert_eq!(
        harness.device(&bob_session.access).await.body["push_registered"],
        false
    );
    let stored = devices::find(&harness.pool, &harness.scope, bob_device)
        .await
        .unwrap()
        .unwrap();
    let again = push::deliver(
        &harness.pool,
        &harness.scope,
        &stored,
        &call,
        sender.as_ref(),
        "cli",
    )
    .await;
    assert!(
        matches!(again, Err(push::DeliverError::NoHandle)),
        "{again:?}"
    );
    assert_eq!(fake.received().len(), 2);

    let actions = harness.audit_actions().await;
    assert!(
        actions.ends_with(&["push_sent".to_owned(), "push_failed".to_owned()]),
        "{actions:?}"
    );
    let audit = harness.audit_text().await;
    let bearer = fake.received()[0]
        .header("authorization")
        .unwrap()
        .to_owned();
    for secret in [TOKEN, bearer.as_str(), &bearer["bearer ".len()..]] {
        assert!(!audit.contains(secret), "{audit}");
    }
    assert!(audit.contains(&account.to_string()), "{audit}");
    assert!(audit.contains("\"reason\": \"Unregistered\""), "{audit}");
    assert!(audit.contains("\"cleared_devices\": 2"), "{audit}");
    harness.finish().await;
}

async fn held_handle(harness: &Harness, device_id: Uuid) -> Option<String> {
    devices::find(&harness.pool, &harness.scope, device_id)
        .await
        .unwrap()
        .unwrap()
        .push
        .map(|push| push.handle)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_device_re_registering_its_own_handle_keeps_it_and_leaves_other_devices_alone() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let bob = harness.user("bob@own.test").await;
    let ada_session = harness.sign_in(ada, None).await;
    let bob_session = harness.sign_in(bob, None).await;
    let ada_device = Uuid::parse_str(ada_session.device_id.as_deref().unwrap()).unwrap();
    let bob_device = Uuid::parse_str(bob_session.device_id.as_deref().unwrap()).unwrap();
    let direct = direct_router(&harness);
    let ada_handle = format!("apns:sandbox:{TOKEN}");
    let bob_handle = format!("apns:sandbox:{}", TOKEN.replace('a', "b"));
    let put = |access: &str, handle: &str| {
        let request = api_request(
            "PUT",
            access,
            Some(DESKTOP_CLIENT),
            Some(registration(handle)),
        );
        let router = direct.clone();
        async move { send(&router, request).await }
    };

    let bob_registered = put(&bob_session.access, &bob_handle).await;
    assert_eq!(
        bob_registered.status,
        StatusCode::OK,
        "{}",
        bob_registered.summary()
    );
    for _ in 0..2 {
        let registered = put(&ada_session.access, &ada_handle).await;
        assert_eq!(
            registered.status,
            StatusCode::OK,
            "{}",
            registered.summary()
        );
        assert_eq!(registered.body["push_registered"], true);
    }

    assert_eq!(
        harness.device(&ada_session.access).await.body["push_registered"],
        true
    );
    assert_eq!(
        held_handle(&harness, ada_device).await.as_deref(),
        Some(ada_handle.as_str())
    );
    assert_eq!(
        held_handle(&harness, bob_device).await.as_deref(),
        Some(bob_handle.as_str())
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_revoked_device_cannot_take_a_handle_and_the_holder_keeps_it() {
    let harness = Harness::new(4).await;
    let ada = harness.user("ada@own.test").await;
    let bob = harness.user("bob@own.test").await;
    let ada_session = harness.sign_in(ada, None).await;
    let bob_session = harness.sign_in(bob, None).await;
    let ada_device = Uuid::parse_str(ada_session.device_id.as_deref().unwrap()).unwrap();
    let bob_device = Uuid::parse_str(bob_session.device_id.as_deref().unwrap()).unwrap();
    let direct = direct_router(&harness);
    let handle = format!("apns:sandbox:{TOKEN}");
    let put = |access: &str| {
        let request = api_request(
            "PUT",
            access,
            Some(DESKTOP_CLIENT),
            Some(registration(&handle)),
        );
        let router = direct.clone();
        async move { send(&router, request).await }
    };

    let held = put(&bob_session.access).await;
    assert_eq!(held.status, StatusCode::OK, "{}", held.summary());
    sqlx::query("update device set status = 'revoked', revoked_at = now() where id = $1")
        .bind(ada_device)
        .execute(&harness.pool)
        .await
        .unwrap();

    let refused = put(&ada_session.access).await;
    assert_eq!(
        refused.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        refused.summary()
    );
    let details = devices::DeviceDetails {
        push: Some(devices::DevicePush {
            handle: handle.clone(),
            hpke_public_key: [7; 32],
            hpke_suite: "x25519-sha256-chacha20poly1305".to_owned(),
        }),
        ..Default::default()
    };
    let rolled_back =
        devices::update_details(&harness.pool, &harness.scope, ada_device, ada, &details).await;
    assert!(
        matches!(rolled_back, Err(StoreError::NotFound)),
        "{rolled_back:?}"
    );

    assert!(!holds_push(&harness, ada_device).await);
    assert_eq!(
        held_handle(&harness, bob_device).await.as_deref(),
        Some(handle.as_str())
    );
    assert_eq!(
        harness.device(&bob_session.access).await.body["push_registered"],
        true
    );
    harness.finish().await;
}
