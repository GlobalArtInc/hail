mod authorize_support;
mod common;
mod signin_support;
mod tokens_support;

use std::collections::BTreeMap;

use authorize_support::{CONSOLE_REDIRECT, assert_page, form, location, page_of, post};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_server::admin::{
    CALLBACK_PATH, CONSOLE_HOME, DEFAULT_COOKIE_NAME, SESSION_PATH, SIGN_IN_COOKIE_NAME,
    SIGN_IN_PATH, SIGN_OUT_PATH,
};
use hail_server::store::admin_roles::{self, AdminRole};
use signin_support::{PASSWORD, SigninHarness};
use tokens_support::{ISSUER, Reply, send};
use url::Url;

const FOREIGN_HOST: &str = "evil.example";

fn request(method: Method, path: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::empty()).unwrap()
}

fn cookie(reply: &Reply, name: &str) -> String {
    let prefix = format!("{name}=");
    reply
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .find(|value| value.starts_with(&prefix))
        .and_then(|value| value.split(';').next())
        .unwrap_or_else(|| panic!("no {name} cookie: {}", reply.summary()))
        .to_owned()
}

fn query_of(location: &str) -> (Url, BTreeMap<String, String>) {
    let url = Url::parse(ISSUER).unwrap().join(location).unwrap();
    let params = url.query_pairs().into_owned().collect();
    (url, params)
}

async fn console_session(harness: &SigninHarness, cookie: &str) -> Reply {
    send(
        &harness.router,
        request(Method::GET, SESSION_PATH, &[("cookie", cookie)]),
    )
    .await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_console_signs_in_on_the_hosted_page_and_signs_out() {
    let harness = SigninHarness::new().await;
    let ada = harness.user("ada@own.test", Some(PASSWORD), false).await;
    admin_roles::grant(&harness.pool, &harness.scope, ada, AdminRole::Admin)
        .await
        .unwrap();

    let started = send(
        &harness.router,
        request(Method::GET, SIGN_IN_PATH, &[("host", FOREIGN_HOST)]),
    )
    .await;
    assert_eq!(
        started.status,
        StatusCode::SEE_OTHER,
        "{}",
        started.summary()
    );
    let pending = cookie(&started, SIGN_IN_COOKIE_NAME);
    let authorize = started.headers[header::LOCATION].to_str().unwrap();
    let (url, sent) = query_of(authorize);
    assert_eq!(url.path(), "/oauth/authorize");
    assert_eq!(sent["client_id"], "hail-console");
    assert_eq!(sent["method"], "local");
    assert_eq!(sent["redirect_uri"], CONSOLE_REDIRECT);

    let shown = send(&harness.router, request(Method::GET, authorize, &[])).await;
    assert_page(&shown, 200);
    let page = page_of(&shown);
    assert_eq!(page.client, "hail-console");
    let inputs = [("username", "ada@own.test"), ("password", PASSWORD)];
    let browser = [("origin", ISSUER), ("sec-fetch-site", "same-origin")];
    let answered = post(&harness, &form(&page, &inputs), &browser, None).await;
    let (back, returned) = location(&answered, StatusCode::SEE_OTHER);
    assert_eq!(back, CONSOLE_REDIRECT);
    assert_eq!(returned["state"], sent["state"]);
    assert_eq!(returned["iss"], ISSUER);

    let back = answered.headers[header::LOCATION].to_str().unwrap();
    let query = Url::parse(back).unwrap().query().unwrap().to_owned();
    let finished = send(
        &harness.router,
        request(
            Method::GET,
            &format!("{CALLBACK_PATH}?{query}"),
            &[("cookie", &pending), ("host", FOREIGN_HOST)],
        ),
    )
    .await;
    assert_eq!(
        finished.status,
        StatusCode::SEE_OTHER,
        "{}",
        finished.summary()
    );
    assert_eq!(finished.headers[header::LOCATION], CONSOLE_HOME);
    let session = cookie(&finished, DEFAULT_COOKIE_NAME);

    let shown = console_session(&harness, &session).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.summary());
    assert_eq!(shown.body["admin"]["email"], "ada@own.test");
    assert_eq!(shown.body["admin"]["id"], ada.to_string());
    let csrf = shown.body["csrf_token"].as_str().unwrap().to_owned();
    assert_eq!(csrf.len(), 43);

    let same_origin = [
        ("cookie", session.as_str()),
        ("origin", ISSUER),
        ("sec-fetch-site", "same-origin"),
    ];
    let refused = send(
        &harness.router,
        request(Method::POST, SIGN_OUT_PATH, &same_origin),
    )
    .await;
    assert_eq!(
        refused.status,
        StatusCode::FORBIDDEN,
        "{}",
        refused.summary()
    );
    assert_eq!(refused.body["code"], "csrf_invalid");
    assert_eq!(
        console_session(&harness, &session).await.status,
        StatusCode::OK
    );

    let mut with_token = same_origin.to_vec();
    with_token.push(("x-csrf-token", &csrf));
    let signed_out = send(
        &harness.router,
        request(Method::POST, SIGN_OUT_PATH, &with_token),
    )
    .await;
    assert_eq!(
        signed_out.status,
        StatusCode::NO_CONTENT,
        "{}",
        signed_out.summary()
    );
    let revoked = harness
        .count(
            "select count(*) from session where client_id = 'hail-console' \
             and console_secret_hash is not null and revoked_at is not null",
        )
        .await;
    assert_eq!(revoked, 1);
    let after = console_session(&harness, &session).await;
    assert_eq!(
        after.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        after.summary()
    );
    assert_eq!(after.body["code"], "unauthenticated");
    harness.finish().await;
}
