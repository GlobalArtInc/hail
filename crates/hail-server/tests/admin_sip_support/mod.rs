#![allow(dead_code)]

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::{Extension, Router};
use hail_server::http::PeerAddr;
use hail_server::secrets::{
    PURPOSE_SIP_ACCOUNT, PgSecretStore, SecretError, SecretFuture, SecretRef, SecretStore,
};
use hail_server::store::OrgScope;
use serde_json::{Value, json};
use tokio::sync::Barrier;
use zeroize::Zeroizing;

use crate::admin_support::{Console, ORIGIN, admin, assert_no_store, sign_in};
use crate::common::secrets::{KEK_A, store};
use crate::tokens_support::{Harness, Reply, send};

pub const SERVERS: &str = "/api/v1/admin/sip-servers";
pub const ACCOUNTS: &str = "/api/v1/admin/sip-accounts";
pub const ASSIGNMENTS: &str = "/api/v1/admin/assignments";
pub const PEER: &str = "203.0.113.7:40000";

pub struct Faulty {
    inner: PgSecretStore,
    pub fail_put: AtomicBool,
    pub fail_delete: AtomicBool,
    pub hang_put: AtomicBool,
    pub hang_delete: AtomicBool,
    gate: Mutex<Option<Arc<Barrier>>>,
}

impl Faulty {
    pub fn new(inner: PgSecretStore) -> Faulty {
        Faulty {
            inner,
            fail_put: AtomicBool::new(false),
            fail_delete: AtomicBool::new(false),
            hang_put: AtomicBool::new(false),
            hang_delete: AtomicBool::new(false),
            gate: Mutex::new(None),
        }
    }

    pub fn hold_puts(&self, together: usize) {
        *self.gate.lock().unwrap() = Some(Arc::new(Barrier::new(together)));
    }

    pub fn release_puts(&self) {
        *self.gate.lock().unwrap() = None;
    }
}

fn refused<'a, T: Send + 'a>() -> SecretFuture<'a, T> {
    Box::pin(std::future::ready(Err(SecretError::Random)))
}

impl SecretStore for Faulty {
    fn put<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, SecretRef> {
        if self.fail_put.load(Ordering::SeqCst) {
            return refused();
        }
        if self.hang_put.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        let gate = self.gate.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.wait().await;
            }
            self.inner.put(scope, purpose, plaintext).await
        })
    }

    fn get<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>> {
        self.inner.get(scope, purpose, reference)
    }

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()> {
        self.inner.replace(scope, purpose, reference, plaintext)
    }

    fn delete<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, ()> {
        if self.fail_delete.load(Ordering::SeqCst) {
            return refused();
        }
        if self.hang_delete.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        self.inner.delete(scope, purpose, reference)
    }
}

#[derive(Clone, Default)]
pub struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub struct Admin {
    pub h: Harness,
    pub console: Console,
    pub router: Router,
    pub faulty: Arc<Faulty>,
}

impl Admin {
    pub async fn new() -> Admin {
        let h = Harness::new(6).await;
        let ada = admin(&h, "ada@own.test").await;
        let console = sign_in(&h, ada).await;
        let faulty = Arc::new(Faulty::new(store(&h.pool, KEK_A, &[])));
        let secrets: Arc<dyn SecretStore> = faulty.clone();
        let router = h.router.clone().layer(Extension(secrets));
        Admin {
            h,
            console,
            router,
            faulty,
        }
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        etag: Option<&str>,
        key: Option<&str>,
    ) -> Reply {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("cookie", &self.console.cookie)
            .header("origin", ORIGIN)
            .header("sec-fetch-site", "same-origin")
            .header("x-csrf-token", &self.console.csrf)
            .extension(PeerAddr(PEER.parse().unwrap()));
        if let Some(etag) = etag {
            builder = builder.header(header::IF_MATCH, etag);
        }
        if let Some(key) = key {
            builder = builder.header("idempotency-key", key);
        }
        let body = match body {
            Some(value) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(value.to_string())
            }
            None => Body::empty(),
        };
        let reply = send(&self.router, builder.body(body).unwrap()).await;
        assert_no_store(&reply);
        reply
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.call(Method::GET, path, None, None, None).await
    }

    pub async fn create(&self, path: &str, body: &Value) -> Value {
        let reply = self.call(Method::POST, path, Some(body), None, None).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.summary());
        assert_eq!(
            reply.headers[header::ETAG].to_str().unwrap(),
            reply.body["etag"].as_str().unwrap()
        );
        reply.body
    }

    pub async fn server(&self, label: &str, domain: &str) -> Value {
        self.create(SERVERS, &server_body(label, domain)).await
    }

    pub async fn account(&self, server: &Value, user: &str, password: &str) -> Value {
        self.create(ACCOUNTS, &account_body(server, user, password))
            .await
    }

    pub async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.h.pool)
            .await
            .unwrap()
    }

    pub async fn secrets(&self) -> i64 {
        self.count("select count(*) from secret where purpose = 'sip_account'")
            .await
    }

    pub async fn secret_ref(&self, account: &Value) -> Option<String> {
        let id = uuid::Uuid::parse_str(account["id"].as_str().unwrap()).unwrap();
        sqlx::query_scalar("select secret_ref from sip_account where id = $1")
            .bind(id)
            .fetch_one(&self.h.pool)
            .await
            .unwrap()
    }

    pub async fn stored_password(&self, reference: &str) -> String {
        let reference: SecretRef = reference.parse().unwrap();
        let plain = self
            .h
            .secrets
            .get(&self.h.scope, PURPOSE_SIP_ACCOUNT, &reference)
            .await
            .unwrap();
        String::from_utf8(plain.to_vec()).unwrap()
    }

    pub async fn audit(&self) -> String {
        self.h.audit_text().await
    }

    pub async fn finish(self) {
        drop(self.router);
        self.h.finish().await;
    }
}

pub fn server_body(label: &str, domain: &str) -> Value {
    json!({
        "label": label,
        "domain": domain,
        "port": null,
        "registrar": null,
        "outbound_proxy": null,
        "register": true,
        "register_expires": 3600,
        "transport": "tls",
        "srtp": "required",
        "allow_self_signed": false,
        "ca_pins": [],
        "rport": true,
        "keepalive": null,
        "nat": {"mode": "none", "urls": []},
        "dtmf": "rfc2833",
        "voicemail_number": null,
        "credential_mode": "static"
    })
}

pub fn account_body(server: &Value, user: &str, password: &str) -> Value {
    json!({
        "sip_server_id": server["id"],
        "user": user,
        "auth_user": user,
        "display_name": format!("Line {user}"),
        "call_display": null,
        "credential_mode": "static",
        "password": password
    })
}

pub fn path(base: &str, value: &Value) -> String {
    format!("{base}/{}", value["id"].as_str().unwrap())
}

pub fn field_errors(reply: &Reply) -> Vec<(String, String)> {
    let mut errors: Vec<(String, String)> = reply.body["errors"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    (
                        item["field"].as_str().unwrap().to_owned(),
                        item["code"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    errors.sort();
    errors
}
