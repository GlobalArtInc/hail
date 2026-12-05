mod auth_support;

use std::sync::atomic::Ordering;

use auth_support::{
    CODE, Harness, PASSWORD, Script, code_reply, credentials_step, inputs, lock, method, s256,
};
use hail_core::auth::{AuthError, ChallengeProgress, SecretKey, SecretKind, SecretStore};
use hail_proto::auth::{FieldKind, OAuthErrorCode};
use serde_json::json;

fn step(name: &str, fields: serde_json::Value) -> serde_json::Value {
    json!({ "status": "step", "step": name, "fields": fields })
}

fn signed_in(progress: ChallengeProgress) -> hail_core::auth::Session {
    match progress {
        ChallengeProgress::SignedIn(session) => session,
        other => panic!("expected a session, got {other:?}"),
    }
}

#[tokio::test]
async fn password_sign_in_binds_the_code_to_an_s256_challenge() {
    let harness = Harness::new(Script::default()).await;
    let session = harness.sign_in().await;

    let challenges = harness.challenges();
    assert_eq!(challenges.len(), 2);
    let first = &challenges[0];
    assert_eq!(first["client_id"], "hail-desktop");
    assert_eq!(first["response_type"], "code");
    assert_eq!(first["method"], "local");
    assert_eq!(first["code_challenge_method"], "S256");
    assert!(!first.contains_key("auth_session"));
    let second = &challenges[1];
    assert_eq!(second["auth_session"], "session-0");
    assert_eq!(second["password"], PASSWORD);
    assert!(!second.contains_key("code_challenge"));

    let tokens = harness.tokens();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0]["grant_type"], "authorization_code");
    assert_eq!(tokens[0]["code"], CODE);
    assert_eq!(s256(&tokens[0]["code_verifier"]), first["code_challenge"]);
    assert!(!tokens[0].contains_key("redirect_uri"));
    assert!(
        lock(&harness.server.fake.client_headers)
            .iter()
            .all(|header| header
                .as_deref()
                .is_some_and(|h| h.contains("hail-desktop")))
    );

    assert_eq!(session.access_token().await.unwrap().expose(), "access-1");
    assert_eq!(session.device_id(), Some("device-1"));
    let issuer = session.issuer().clone();
    let stored = |kind| {
        harness
            .store
            .load(&SecretKey::new(kind, &issuer))
            .unwrap()
            .map(|secret| secret.expose().to_owned())
    };
    assert_eq!(
        stored(SecretKind::RefreshToken).as_deref(),
        Some("refresh-1")
    );
    assert_eq!(stored(SecretKind::DeviceId).as_deref(), Some("device-1"));
    assert_eq!(harness.server.fake.refreshes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_extra_step_with_a_known_field_kind_needs_no_code_change() {
    let otp = step(
        "otp",
        json!([{ "name": "otp_code", "kind": "otp", "label": "One-time code" }]),
    );
    let script = Script {
        challenge: vec![(200, credentials_step()), (200, otp), (200, code_reply())],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    let progress = signin
        .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
        .await
        .unwrap();
    let ChallengeProgress::Step(prompt) = progress else {
        panic!("expected the otp step, got {progress:?}");
    };
    assert_eq!(prompt.step, "otp");
    assert_eq!(prompt.fields[0].kind, FieldKind::Otp);
    let session = signed_in(
        signin
            .answer(inputs(&[("otp_code", "123456")]))
            .await
            .unwrap(),
    );
    assert_eq!(session.access_token().await.unwrap().expose(), "access-1");
    let challenges = harness.challenges();
    assert_eq!(challenges[2]["auth_session"], "session-1");
    assert_eq!(challenges[2]["otp_code"], "123456");
}

#[tokio::test]
async fn an_unknown_field_kind_or_status_stops_the_sign_in_cleanly() {
    let scanner = step(
        "scan",
        json!([{ "name": "print", "kind": "fingerprint", "label": "Touch the sensor" }]),
    );
    let script = Script {
        challenge: vec![(200, credentials_step()), (200, scanner)],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    let progress = signin
        .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
        .await
        .unwrap();
    assert!(matches!(progress, ChallengeProgress::NeedsNewerVersion));
    assert_eq!(
        signin.answer(inputs(&[("print", "x")])).await.err(),
        Some(AuthError::Finished)
    );
    assert_eq!(harness.challenges().len(), 2);
    assert!(harness.tokens().is_empty());

    harness.server.script().challenge = vec![(200, json!({ "status": "wait", "interval": 5 }))];
    lock(&harness.server.fake.challenges).clear();
    let mut waiting = harness.client.challenge(&server, "local").unwrap();
    assert!(matches!(
        waiting.begin().await.unwrap(),
        ChallengeProgress::NeedsNewerVersion
    ));
    assert_eq!(waiting.begin().await.err(), Some(AuthError::Finished));
}

#[tokio::test]
async fn inputs_that_do_not_match_the_step_are_not_sent() {
    let choice = step(
        "pick",
        json!([{ "name": "factor", "kind": "choice", "label": "Factor",
                 "options": [{ "value": "sms", "label": "SMS" }] }]),
    );
    let script = Script {
        challenge: vec![(200, choice)],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    for (pairs, field) in [
        (vec![("factor", "sms"), ("client_id", "x")], "client_id"),
        (vec![], "factor"),
        (vec![("factor", "voice")], "factor"),
    ] {
        assert_eq!(
            signin.answer(inputs(&pairs)).await.err(),
            Some(AuthError::InvalidInput(field.to_owned()))
        );
    }
    assert_eq!(harness.challenges().len(), 1);
}

#[tokio::test]
async fn a_terminal_error_ends_the_sign_in() {
    let script = Script {
        challenge: vec![
            (200, credentials_step()),
            (
                400,
                json!({ "error": "invalid_session", "error_description": "expired" }),
            ),
        ],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    let refused = signin
        .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
        .await
        .err();
    assert!(
        matches!(
            &refused,
            Some(AuthError::OAuth {
                endpoint: "challenge",
                code: OAuthErrorCode::InvalidSession,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(
        signin.answer(inputs(&[("username", "ada")])).await.err(),
        Some(AuthError::Finished)
    );
}

#[tokio::test]
async fn a_redirect_from_the_token_endpoint_is_not_followed() {
    let script = Script {
        token_redirect: true,
        methods: vec![method("local", "challenge")],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    let refused = signin
        .answer(inputs(&[("username", "ada"), ("password", PASSWORD)]))
        .await
        .err();
    assert_eq!(
        refused,
        Some(AuthError::UnexpectedStatus {
            endpoint: "token",
            status: 307
        })
    );
    assert_eq!(harness.server.fake.elsewhere_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_busy_server_keeps_the_step_so_the_same_answer_can_be_sent_again() {
    let script = Script {
        challenge: vec![
            (200, credentials_step()),
            (503, json!({ "error": "temporarily_unavailable" })),
            (200, code_reply()),
        ],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    let mut signin = harness.client.challenge(&server, "local").unwrap();
    signin.begin().await.unwrap();
    let answer = || inputs(&[("username", "ada"), ("password", PASSWORD)]);
    let busy = signin.answer(answer()).await.err();
    assert!(
        matches!(
            &busy,
            Some(AuthError::OAuth {
                code: OAuthErrorCode::TemporarilyUnavailable,
                ..
            })
        ),
        "{busy:?}"
    );
    let session = signed_in(signin.answer(answer()).await.unwrap());
    assert_eq!(session.access_token().await.unwrap().expose(), "access-1");
    assert_eq!(harness.challenges()[2]["auth_session"], "session-0");
}
