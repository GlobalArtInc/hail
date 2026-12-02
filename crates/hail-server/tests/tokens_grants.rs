mod common;
mod tokens_support;

use axum::http::StatusCode;
use hail_proto::Secret;
use hail_proto::auth::{AuthorizationCodeGrant, ClientId, RefreshTokenGrant};
use hail_proto::client::ClientInfo;
use hail_server::tokens::GrantError;
use serde_json::json;
use time::Duration;
use tokens_support::{
    CLI_CLIENT, DESKTOP_CLIENT, Harness, api_request, assert_invalid_grant, assert_invalid_token,
    assert_not_cached, code_form, issued, revoke_form, send,
};

const LOOPBACK: &str = "http://127.0.0.1:53111/cb";

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn code_tokens_device_refresh_and_revoke_form_one_cycle() {
    let harness = Harness::new(4).await;
    let user = harness.user("ada@own.test").await;
    let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
    let reply = harness
        .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_not_cached(&reply);
    assert_eq!(reply.body["token_type"], "Bearer");
    assert_eq!(reply.body["expires_in"], 600);
    assert!(reply.body.get("scope").is_none());
    let first = issued(&reply);
    let device_id = first.device_id.clone().unwrap();

    let shown = harness.device(&first.access).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.text);
    assert_eq!(shown.body["id"], device_id.as_str());
    assert_eq!(shown.body["platform"], "macos");
    assert_eq!(shown.body["status"], "active");
    assert_eq!(shown.body["push_registered"], false);

    let update = json!({
        "model": "MacBookPro18,3",
        "os_version": "15.1",
        "push": {
            "handle": "sealed-handle",
            "hpke_public_key": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
            "hpke_suite": "x25519-sha256-chacha20poly1305"
        }
    });
    let put = send(
        &harness.router,
        api_request("PUT", &first.access, Some(DESKTOP_CLIENT), Some(update)),
    )
    .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text);
    assert_eq!(put.body["model"], "MacBookPro18,3");
    assert_eq!(put.body["push_registered"], true);
    let cleared = send(
        &harness.router,
        api_request("PUT", &first.access, Some(DESKTOP_CLIENT), Some(json!({}))),
    )
    .await;
    assert!(cleared.body.get("model").is_none());
    assert_eq!(cleared.body["push_registered"], false);

    let refreshed = harness.refresh(&first.refresh).await;
    assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.text);
    assert_not_cached(&refreshed);
    let second = issued(&refreshed);
    assert_ne!(second.refresh, first.refresh);
    assert_eq!(second.device_id.as_deref(), Some(device_id.as_str()));
    assert_eq!(harness.device(&second.access).await.status, StatusCode::OK);

    let revoked = harness
        .post(
            "/oauth/revoke",
            &revoke_form("hail-desktop", &second.refresh),
            Some(DESKTOP_CLIENT),
        )
        .await;
    assert_eq!(revoked.status, StatusCode::OK);
    assert_not_cached(&revoked);
    assert_invalid_token(&harness.device(&second.access).await);
    assert_invalid_grant(&harness.refresh(&second.refresh).await);
    let unknown = harness
        .post(
            "/oauth/revoke",
            &revoke_form("hail-desktop", &"x".repeat(43)),
            Some(DESKTOP_CLIENT),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::OK);

    let actions = harness.audit_actions().await;
    for action in ["token_issued", "token_refreshed", "session_revoked"] {
        assert!(actions.iter().any(|seen| seen == action), "{actions:?}");
    }
    let audit = harness.audit_text().await;
    for secret in [
        &first.access,
        &first.refresh,
        &second.access,
        &second.refresh,
    ] {
        assert!(!audit.contains(secret.as_str()));
    }
    assert!(!audit.contains(code.expose()) && !audit.contains(&verifier));
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn pkce_client_and_redirect_must_match_and_a_failed_attempt_burns_the_code() {
    let harness = Harness::new(4).await;
    let user = harness.user("bob@own.test").await;

    let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
    let wrong = format!("{}x", &verifier[..verifier.len() - 1]);
    assert_invalid_grant(&harness.exchange(&code, &wrong, Some(DESKTOP_CLIENT)).await);
    assert_invalid_grant(
        &harness
            .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
            .await,
    );

    let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
    let other_client = harness
        .post(
            "/oauth/token",
            &code_form("hail-cli", &code, &verifier, None),
            Some(CLI_CLIENT),
        )
        .await;
    assert_invalid_grant(&other_client);

    let (code, verifier) = harness
        .code(user, "hail-desktop", None, Some(LOOPBACK))
        .await;
    let other_redirect = harness
        .post(
            "/oauth/token",
            &code_form(
                "hail-desktop",
                &code,
                &verifier,
                Some("http://127.0.0.1:53112/cb"),
            ),
            Some(DESKTOP_CLIENT),
        )
        .await;
    assert_invalid_grant(&other_redirect);

    let (code, verifier) = harness
        .code(user, "hail-desktop", None, Some(LOOPBACK))
        .await;
    assert_invalid_grant(
        &harness
            .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
            .await,
    );

    let (code, verifier) = harness
        .code(user, "hail-desktop", None, Some(LOOPBACK))
        .await;
    let matching = harness
        .post(
            "/oauth/token",
            &code_form("hail-desktop", &code, &verifier, Some(LOOPBACK)),
            Some(DESKTOP_CLIENT),
        )
        .await;
    assert_eq!(matching.status, StatusCode::OK, "{}", matching.text);

    let unknown = Secret::new("A".repeat(43));
    assert_invalid_grant(
        &harness
            .exchange(&unknown, &verifier, Some(DESKTOP_CLIENT))
            .await,
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn codes_expire_sixty_seconds_after_issue() {
    let harness = Harness::new(4).await;
    let user = harness.user("cy@own.test").await;
    let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
    harness.clock.advance(Duration::seconds(59));
    let reply = harness
        .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
    harness.clock.advance(Duration::seconds(60));
    assert_invalid_grant(
        &harness
            .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
            .await,
    );
    let metrics = String::from_utf8(harness.tokens.metrics().render().unwrap()).unwrap();
    assert!(
        metrics
            .contains(r#"hail_token_rejections_total{endpoint="token",reason="code_expired"} 1"#),
        "{metrics}"
    );
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reused_code_revokes_the_tokens_issued_for_it() {
    let harness = Harness::new(4).await;
    let user = harness.user("dee@own.test").await;
    let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
    let first = harness
        .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
        .await;
    assert_eq!(first.status, StatusCode::OK);
    let first = issued(&first);
    assert_eq!(harness.device(&first.access).await.status, StatusCode::OK);

    assert_invalid_grant(
        &harness
            .exchange(&code, &verifier, Some(DESKTOP_CLIENT))
            .await,
    );
    assert_invalid_token(&harness.device(&first.access).await);
    assert_invalid_grant(&harness.refresh(&first.refresh).await);
    let audit = harness.audit_text().await;
    assert!(audit.contains("authorization_code_reuse"), "{audit}");
    assert!(!audit.contains(code.expose()));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_exchanges_of_one_code_succeed_exactly_once() {
    let harness = Harness::new(12).await;
    let user = harness.user("eve@own.test").await;
    let info = ClientInfo::parse(DESKTOP_CLIENT).unwrap();
    for _ in 0..5 {
        let (code, verifier) = harness.code(user, "hail-desktop", None, None).await;
        let grant = AuthorizationCodeGrant {
            client_id: ClientId::Desktop,
            code,
            code_verifier: Secret::new(verifier),
            redirect_uri: None,
        };
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let tokens = harness.tokens.clone();
            let grant = grant.clone();
            let info = info.clone();
            tasks.push(tokio::spawn(async move {
                tokens.exchange_code(&grant, Some(&info)).await
            }));
        }
        let mut successes = 0;
        for task in tasks {
            match task.await.unwrap() {
                Ok(_) => successes += 1,
                Err(GrantError::Rejected(_)) => {}
                Err(error) => panic!("unexpected failure: {error}"),
            }
        }
        assert_eq!(successes, 1);
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_reused_refresh_token_revokes_the_family_and_is_audited() {
    let harness = Harness::new(4).await;
    let user = harness.user("fay@own.test").await;
    let first = harness.sign_in(user, None).await;
    let second = issued(&harness.refresh(&first.refresh).await);

    assert_invalid_grant(&harness.refresh(&first.refresh).await);
    assert_invalid_grant(&harness.refresh(&second.refresh).await);
    assert_invalid_token(&harness.device(&second.access).await);

    let audit = harness.audit_text().await;
    let line = audit
        .lines()
        .find(|line| line.contains("refresh_reuse_detected"))
        .unwrap_or_else(|| panic!("{audit}"));
    assert!(line.starts_with(&format!("user:{user} ")));
    assert!(line.contains("session:"));
    assert!(line.contains(first.device_id.as_deref().unwrap()));
    for secret in [
        &first.refresh,
        &second.refresh,
        &first.access,
        &second.access,
    ] {
        assert!(!audit.contains(secret.as_str()));
    }
    let metrics = String::from_utf8(harness.tokens.metrics().render().unwrap()).unwrap();
    assert!(metrics.contains(r#"hail_token_reuse_detected_total{kind="refresh_token"} 1"#));
    harness.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_refreshes_of_one_token_rotate_exactly_once() {
    let harness = Harness::new(12).await;
    let user = harness.user("gus@own.test").await;
    let info = ClientInfo::parse(DESKTOP_CLIENT).unwrap();
    for _ in 0..5 {
        let signed_in = harness.sign_in(user, None).await;
        let grant = RefreshTokenGrant {
            client_id: ClientId::Desktop,
            refresh_token: Secret::new(signed_in.refresh),
        };
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let tokens = harness.tokens.clone();
            let grant = grant.clone();
            let info = info.clone();
            tasks.push(tokio::spawn(async move {
                tokens.refresh(&grant, Some(&info)).await
            }));
        }
        let mut successes = 0;
        for task in tasks {
            match task.await.unwrap() {
                Ok(_) => successes += 1,
                Err(GrantError::Rejected(_)) => {}
                Err(error) => panic!("unexpected failure: {error}"),
            }
        }
        assert_eq!(successes, 1);
    }
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_refresh_token_works_only_for_the_client_it_was_issued_to() {
    let harness = Harness::new(4).await;
    let user = harness.user("hal@own.test").await;
    let signed_in = harness.sign_in(user, None).await;
    let foreign = harness
        .post(
            "/oauth/token",
            &tokens_support::refresh_form("hail-cli", &signed_in.refresh),
            Some(CLI_CLIENT),
        )
        .await;
    assert_invalid_grant(&foreign);
    let own = harness.refresh(&signed_in.refresh).await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.text);
    harness.finish().await;
}
