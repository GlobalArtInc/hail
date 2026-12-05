mod auth_support;

use std::sync::Arc;

use auth_support::{
    FakeSrv, Form, Harness, NoBrowser, Script, credentials_step, method, parse_form,
};
use hail_core::auth::{AuthClient, Server, Transport};

fn binding_script() -> Script {
    Script {
        methods: vec![method("local", "challenge"), method("sso", "browser")],
        challenge: vec![
            (200, credentials_step()),
            (200, credentials_step()),
            (200, credentials_step()),
            (200, auth_support::code_reply()),
        ],
        ..Script::default()
    }
}

async fn discover(client: &AuthClient, harness: &Harness) -> Server {
    client.discover(&harness.server.url()).await.unwrap()
}

async fn authorize_query(client: &AuthClient, server: &Server) -> Form {
    let signin = client.browser(server, "sso").await.unwrap();
    parse_form(signin.authorize_url().query().unwrap())
}

fn is_random_base64url(value: &str) -> bool {
    value.len() >= 43
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[tokio::test]
async fn every_sign_in_uses_a_fresh_pkce_verifier_and_state() {
    let harness = Harness::build(
        binding_script(),
        Arc::new(NoBrowser),
        FakeSrv::default(),
        Transport::TlsOrLoopbackHttp,
    )
    .await;
    let server = discover(&harness.client, &harness).await;
    for _ in 0..2 {
        let mut signin = harness.client.challenge(&server, "local").unwrap();
        signin.begin().await.unwrap();
    }
    let challenges = harness.challenges();
    let browsers = [
        authorize_query(&harness.client, &server).await,
        authorize_query(&harness.client, &server).await,
    ];
    let values = [
        challenges[0]["code_challenge"].as_str(),
        challenges[1]["code_challenge"].as_str(),
        browsers[0]["code_challenge"].as_str(),
        browsers[1]["code_challenge"].as_str(),
        browsers[0]["state"].as_str(),
        browsers[1]["state"].as_str(),
    ];
    for (index, value) in values.iter().enumerate() {
        assert!(is_random_base64url(value), "{value}");
        assert!(!values[..index].contains(value), "{value} repeats");
    }
}

#[tokio::test]
async fn the_stored_device_id_is_sent_with_every_later_sign_in() {
    let harness = Harness::build(
        binding_script(),
        Arc::new(NoBrowser),
        FakeSrv::default(),
        Transport::TlsOrLoopbackHttp,
    )
    .await;
    let server = discover(&harness.client, &harness).await;
    let first_browser = authorize_query(&harness.client, &server).await;
    assert!(!first_browser.contains_key("device_id"));
    let mut first = harness.client.challenge(&server, "local").unwrap();
    first.begin().await.unwrap();
    assert!(!harness.challenges()[0].contains_key("device_id"));

    harness.server.script().challenge = vec![
        (200, credentials_step()),
        (200, auth_support::code_reply()),
        (200, credentials_step()),
    ];
    harness.server.fake.challenges.lock().unwrap().clear();
    let session = harness.sign_in().await;
    assert_eq!(session.device_id(), Some("device-1"));

    let mut second = harness.client.challenge(&server, "local").unwrap();
    second.begin().await.unwrap();
    assert_eq!(harness.challenges()[2]["device_id"], "device-1");
    let second_browser = authorize_query(&harness.client, &server).await;
    assert_eq!(second_browser["device_id"], "device-1");
}
