#![allow(dead_code)]

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use hail_proto::auth::ClientId;
use hail_server::admin::{
    CALLBACK_PATH, DEFAULT_COOKIE_NAME, SESSION_PATH, SIGN_IN_COOKIE_NAME, SIGN_IN_PATH,
};
use hail_server::store::admin_roles::{self, AdminRole};
use hail_server::tokens::CodeParams;
use serde_json::Value;
use url::Url;
use uuid::Uuid;

use crate::signin_support::{PASSWORD, SigninHarness};
use crate::tokens_support::{ISSUER, Reply, send};

pub const ADMIN_BASE: &str = "/api/v1/admin";

pub struct Console {
    pub cookie: String,
    pub csrf: String,
}

pub struct Crud {
    pub h: SigninHarness,
    pub admin: Uuid,
    pub console: Console,
}

fn cookie_pair(reply: &Reply, name: &str) -> String {
    reply
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .find(|value| value.starts_with(&format!("{name}=")))
        .and_then(|value| value.split(';').next().map(str::to_owned))
        .unwrap_or_else(|| panic!("no {name} cookie: {}", reply.summary()))
}

pub async fn sign_in(h: &SigninHarness, user: Uuid) -> Console {
    let start = Request::get(SIGN_IN_PATH).body(Body::empty()).unwrap();
    let reply = send(&h.router, start).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.summary());
    let location = Url::parse(ISSUER)
        .unwrap()
        .join(reply.headers[header::LOCATION].to_str().unwrap())
        .unwrap();
    let value = |name: &str| {
        location
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
            .unwrap()
    };
    let pending = cookie_pair(&reply, SIGN_IN_COOKIE_NAME);
    let code = h
        .tokens
        .issue_code(&CodeParams {
            client_id: ClientId::Console,
            user_id: user,
            code_challenge: value("code_challenge"),
            device_id: None,
            redirect_uri: Some(value("redirect_uri")),
        })
        .await
        .unwrap();
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("code", code.expose())
        .append_pair("state", &value("state"))
        .finish();
    let callback = Request::get(format!("{CALLBACK_PATH}?{query}"))
        .header(header::COOKIE, &pending)
        .body(Body::empty())
        .unwrap();
    let reply = send(&h.router, callback).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.summary());
    let cookie = cookie_pair(&reply, DEFAULT_COOKIE_NAME);
    let session = Request::get(SESSION_PATH)
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let reply = send(&h.router, session).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.summary());
    Console {
        cookie,
        csrf: reply.body["csrf_token"].as_str().unwrap().to_owned(),
    }
}

pub async fn admin_user(h: &SigninHarness, email: &str) -> Uuid {
    let user = h.user(email, Some(PASSWORD), false).await;
    admin_roles::grant(&h.pool, &h.scope, user, AdminRole::Admin)
        .await
        .unwrap();
    user
}

impl Crud {
    pub async fn new() -> Crud {
        let h = SigninHarness::new().await;
        let admin = admin_user(&h, "ada@own.test").await;
        let console = sign_in(&h, admin).await;
        Crud { h, admin, console }
    }

    pub async fn finish(self) {
        self.h.finish().await;
    }

    pub async fn call_as(
        &self,
        console: &Console,
        method: Method,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> Reply {
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("{ADMIN_BASE}{path}"))
            .header(header::COOKIE, &console.cookie)
            .header(header::ORIGIN, ISSUER)
            .header("sec-fetch-site", "same-origin")
            .header("x-csrf-token", &console.csrf);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        send(&self.h.router, request).await
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> Reply {
        self.call_as(&self.console, method, path, body, headers)
            .await
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.call(Method::GET, path, None, &[]).await
    }

    pub async fn post(&self, path: &str, body: Option<Value>) -> Reply {
        self.call(Method::POST, path, body, &[]).await
    }

    pub async fn audit_count(&self, action: &str) -> i64 {
        sqlx::query_scalar("select count(*) from audit_event where action = $1")
            .bind(action)
            .fetch_one(&self.h.pool)
            .await
            .unwrap()
    }

    pub async fn wait_for_lock_waiters(&self, wanted: i64) {
        for _ in 0..500 {
            let waiting: i64 = sqlx::query_scalar(
                "select count(*) from pg_stat_activity \
                 where datname = current_database() and wait_event_type = 'Lock'",
            )
            .fetch_one(&self.h.pool)
            .await
            .unwrap();
            if waiting >= wanted {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("fewer than {wanted} transactions waited for a row lock");
    }

    pub async fn audit_text(&self) -> String {
        sqlx::query_scalar::<_, String>(
            "select coalesce(string_agg(actor || ' ' || action || ' ' || coalesce(target, '') \
             || ' ' || details::text, E'\\n' order by at, id), '') from audit_event",
        )
        .fetch_one(&self.h.pool)
        .await
        .unwrap()
    }
}

pub fn etag(reply: &Reply) -> String {
    let header = reply.headers[header::ETAG].to_str().unwrap().to_owned();
    assert_eq!(
        reply.body["etag"].as_str(),
        Some(header.as_str()),
        "{}",
        reply.summary()
    );
    header
}

pub fn assert_problem(reply: &Reply, status: StatusCode, code: &str) {
    assert_eq!(reply.status, status, "{}", reply.summary());
    assert_eq!(reply.body["code"], code, "{}", reply.summary());
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert!(
        reply.body["request_id"].as_str().is_some(),
        "{}",
        reply.summary()
    );
}

pub fn assert_no_store(reply: &Reply) {
    assert_eq!(
        reply.headers[header::CACHE_CONTROL],
        "no-store",
        "{}",
        reply.summary()
    );
    assert_eq!(
        reply.headers[header::PRAGMA],
        "no-cache",
        "{}",
        reply.summary()
    );
}
