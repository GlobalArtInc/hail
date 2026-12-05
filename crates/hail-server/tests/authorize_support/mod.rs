#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::SocketAddr;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use hail_proto::Secret;
use hail_server::http::PeerAddr;
use hail_server::tokens::codes::s256_challenge;
use url::form_urlencoded;

use crate::signin_support::{METHOD, SigninHarness};
use crate::tokens_support::{self, ISSUER, Reply, send};

pub const AUTHORIZE_PATH: &str = "/oauth/authorize";
pub const DESKTOP_REDIRECT: &str = "http://127.0.0.1:53124/cb";
pub const CONSOLE_REDIRECT: &str = "https://hail.example.com/console/callback";
pub const STATE: &str = "st-4f9a b&c";

pub struct Page {
    pub client: String,
    pub session: String,
    pub csrf: String,
}

pub struct Opened {
    pub page: Page,
    pub verifier: String,
    pub reply: Reply,
}

pub fn encode(pairs: &[(&str, &str)]) -> String {
    let mut out = form_urlencoded::Serializer::new(String::new());
    for (name, value) in pairs {
        out.append_pair(name, value);
    }
    out.finish()
}

pub fn authorize_query(client: &str, redirect: &str, verifier: &str) -> String {
    encode(&[
        ("response_type", "code"),
        ("client_id", client),
        ("method", METHOD),
        ("redirect_uri", redirect),
        ("state", STATE),
        ("code_challenge", &s256_challenge(verifier)),
        ("code_challenge_method", "S256"),
    ])
}

fn with_peer(mut request: Request<Body>, peer: Option<&str>) -> Request<Body> {
    if let Some(peer) = peer {
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(PeerAddr(peer));
    }
    request
}

pub async fn get(harness: &SigninHarness, query: &str, peer: Option<&str>) -> Reply {
    let request = Request::get(format!("{AUTHORIZE_PATH}?{query}"))
        .body(Body::empty())
        .unwrap();
    send(&harness.router, with_peer(request, peer)).await
}

pub async fn post(
    harness: &SigninHarness,
    form: &str,
    headers: &[(&str, &str)],
    peer: Option<&str>,
) -> Reply {
    let mut builder = Request::post(AUTHORIZE_PATH)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder.body(Body::from(form.to_owned())).unwrap();
    send(&harness.router, with_peer(request, peer)).await
}

pub fn hidden(reply: &Reply, name: &str) -> String {
    let marker = format!("name=\"{name}\" value=\"");
    let start = reply
        .raw()
        .find(&marker)
        .unwrap_or_else(|| panic!("no {name} field: {}", reply.summary()))
        + marker.len();
    let end = reply.raw()[start..].find('"').unwrap() + start;
    reply.raw()[start..end].to_owned()
}

pub fn page_of(reply: &Reply) -> Page {
    Page {
        client: hidden(reply, "client_id"),
        session: hidden(reply, "auth_session"),
        csrf: hidden(reply, "csrf_token"),
    }
}

pub fn assert_page(reply: &Reply, status: u16) {
    assert_eq!(reply.status.as_u16(), status, "{}", reply.summary());
    assert!(reply.headers.get(header::LOCATION).is_none());
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert_secured(reply);
}

pub fn assert_secured(reply: &Reply) {
    let policy = reply.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(policy.starts_with("default-src 'none'; style-src 'sha256-"));
    assert!(policy.contains("; form-action 'self'"));
    assert!(policy.ends_with("; frame-ancestors 'none'; base-uri 'none'"));
    assert_eq!(reply.headers[header::X_FRAME_OPTIONS], "DENY");
    assert_eq!(reply.headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(reply.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    tokens_support::assert_not_cached(reply);
}

pub fn location(reply: &Reply, status: StatusCode) -> (String, BTreeMap<String, String>) {
    assert_eq!(reply.status, status, "{}", reply.summary());
    assert_secured(reply);
    let location = reply.headers[header::LOCATION].to_str().unwrap();
    let (base, query) = location.split_once('?').unwrap();
    let params = form_urlencoded::parse(query.as_bytes())
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    (base.to_owned(), params)
}

pub fn returned_code(reply: &Reply, redirect: &str) -> Secret {
    let (base, params) = location(reply, StatusCode::SEE_OTHER);
    assert_eq!(base, redirect);
    assert_eq!(params["state"], STATE);
    assert_eq!(params["iss"], ISSUER);
    assert!(!params.contains_key("error"), "{params:?}");
    Secret::new(params["code"].clone())
}

pub fn returned_error(reply: &Reply, status: StatusCode, error: &str) -> BTreeMap<String, String> {
    let (base, params) = location(reply, status);
    assert!(
        base == DESKTOP_REDIRECT || base == CONSOLE_REDIRECT,
        "{base}"
    );
    assert_eq!(params["error"], error, "{params:?}");
    assert!(!params.contains_key("code"));
    params
}

pub fn form(page: &Page, inputs: &[(&str, &str)]) -> String {
    let mut pairs = vec![
        ("client_id", page.client.as_str()),
        ("auth_session", page.session.as_str()),
        ("csrf_token", page.csrf.as_str()),
    ];
    pairs.extend_from_slice(inputs);
    encode(&pairs)
}

pub async fn open(harness: &SigninHarness, client: &str, redirect: &str) -> Opened {
    let verifier = tokens_support::verifier();
    let reply = get(harness, &authorize_query(client, redirect, &verifier), None).await;
    assert_page(&reply, 200);
    Opened {
        page: page_of(&reply),
        verifier,
        reply,
    }
}

pub async fn submit(harness: &SigninHarness, page: &Page, inputs: &[(&str, &str)]) -> Reply {
    post(harness, &form(page, inputs), &[], None).await
}

pub async fn sessions(harness: &SigninHarness) -> i64 {
    harness.count("select count(*) from signin_session").await
}
