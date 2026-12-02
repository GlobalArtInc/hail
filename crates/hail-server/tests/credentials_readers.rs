mod common;
mod credentials_support;
mod profile_support;
mod tokens_support;

use std::sync::Arc;

use axum::Extension;
use axum::http::{StatusCode, header};
use credentials_support::*;
use hail_server::api::CredentialsApi;
use hail_server::config::CredentialsConfig;
use hail_server::http;
use hail_server::oauth::OAuthState;
use hail_server::secrets::SecretStore;
use profile_support::assign_user;
use tokens_support::{DESKTOP_CLIENT, Harness, app_state, limits, send};

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn busy_body_readers_refuse_only_requests_that_carry_a_body() {
    let h = Harness::new(4).await;
    let oauth = OAuthState::new(h.tokens.clone(), limits(10_000, 100_000));
    let readers = oauth.body_readers();
    let secrets: Arc<dyn SecretStore> = h.secrets.clone();
    let api = http::app_router_with(
        app_state(h.pool.clone()),
        oauth,
        CredentialsApi::new(&CredentialsConfig::default()),
        true,
    )
    .layer(Extension(secrets));
    let ada = h.user("ada@own.test").await;
    let direct = line(&h, "sip:1001@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, direct, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    let id = direct.to_string();
    let with_body = || {
        request(
            "POST",
            &access,
            &id,
            Some(DESKTOP_CLIENT),
            Some(("application/json", "{}")),
        )
    };

    let held = readers
        .try_acquire_many(u32::try_from(http::MAX_CONCURRENT_BODIES).unwrap())
        .unwrap();
    assert_eq!(readers.available_permits(), 0);

    let busy = send(&api, with_body()).await;
    refused(&busy, StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    assert_eq!(busy.headers[header::RETRY_AFTER], "5");
    assert!(audit_rows(&h, DELIVERED).await.is_empty());
    assert!(audit_rows(&h, DENIED).await.is_empty());

    let empty = delivered(&fetch(&api, &access, direct).await);
    assert!(
        empty.password.expose() == PASSWORD,
        "the delivered password differs from the stored one"
    );
    assert_eq!(readers.available_permits(), 0);

    drop(held);
    let released = delivered(&send(&api, with_body()).await);
    assert!(
        released.password.expose() == PASSWORD,
        "the delivered password differs from the stored one"
    );
    assert_eq!(audit_rows(&h, DELIVERED).await.len(), 2);
    assert!(audit_rows(&h, DENIED).await.is_empty());
}
