#![allow(dead_code)]

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Extension;
use hail_server::admin::SipChecks;
use hail_server::config::AdminConfig;
use hail_sipcheck::{
    Limits, LookupError, LookupFuture, NaptrRecord, Resolver, RootCertStore, SrvRecord,
};
use serde_json::{Value, json};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;

use crate::admin_sip_support::Admin;

pub const DOMAIN: &str = "pbx.check.test";
pub const FORM: &str = "/api/v1/admin/sip-servers/check";

pub struct Loopback;

impl Resolver for Loopback {
    fn addresses<'a>(&'a self, host: &'a str) -> LookupFuture<'a, Vec<IpAddr>> {
        Box::pin(async move {
            if host == DOMAIN {
                Ok(vec![IpAddr::from([127, 0, 0, 1])])
            } else {
                Err(LookupError::Failed)
            }
        })
    }

    fn srv<'a>(&'a self, _name: &'a str) -> LookupFuture<'a, Vec<SrvRecord>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn naptr<'a>(&'a self, _name: &'a str) -> LookupFuture<'a, Vec<NaptrRecord>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub struct Registrar {
    pub port: u16,
    hits: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for Registrar {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn header<'a>(request: &'a str, name: &str) -> &'a str {
    request
        .split("\r\n")
        .find(|line| line.starts_with(name))
        .unwrap_or_default()
}

fn answer(request: &str) -> String {
    let code = if request.starts_with("REGISTER ") {
        401
    } else {
        200
    };
    format!(
        "SIP/2.0 {code} Stand\r\n{}\r\n{}\r\n{};tag=stand\r\n{}\r\n{}\r\nContent-Length: 0\r\n\r\n",
        header(request, "Via:"),
        header(request, "From:"),
        header(request, "To:"),
        header(request, "Call-ID:"),
        header(request, "CSeq:"),
    )
}

impl Registrar {
    pub async fn start(delay: Duration) -> Registrar {
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let port = socket.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&hits);
        let task = tokio::spawn(async move {
            let mut buffer = vec![0u8; 65_536];
            while let Ok((length, peer)) = socket.recv_from(&mut buffer).await {
                counted.fetch_add(1, Ordering::SeqCst);
                let reply = answer(&String::from_utf8_lossy(&buffer[..length]));
                let socket = Arc::clone(&socket);
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    let _ = socket.send_to(reply.as_bytes(), peer).await;
                });
            }
        });
        Registrar { port, hits, task }
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

pub fn limits() -> Limits {
    Limits {
        total: Duration::from_secs(6),
        udp_wait: Duration::from_millis(1500),
        udp_retransmits: [Duration::from_millis(500), Duration::from_millis(500)],
        tcp_connect: Duration::from_secs(1),
        tls_connect: Duration::from_secs(1),
        response: Duration::from_secs(1),
        ..Limits::default()
    }
}

pub async fn checking(per_minute: u32, allow_private: bool) -> Admin {
    let mut admin = Admin::new().await;
    let config = AdminConfig {
        sip_check_allow_private: allow_private,
        sip_check_per_minute: per_minute,
    };
    let checks = SipChecks::new(
        &config,
        Arc::new(Loopback),
        Arc::new(RootCertStore::empty()),
    )
    .with_limits(limits());
    admin.router = admin.router.clone().layer(Extension(Arc::new(checks)));
    admin
}

pub fn check_body(port: u16) -> Value {
    json!({
        "domain": DOMAIN,
        "port": port,
        "transport": "udp",
        "srtp": "off",
        "allow_self_signed": false,
        "ca_pins": [],
    })
}
