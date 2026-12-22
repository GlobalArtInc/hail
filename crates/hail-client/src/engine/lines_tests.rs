use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use hail_proto::Secret as ProtoSecret;
use hail_proto::profile::{Account, CredentialMode, Edge};
use hail_sip::AudioDevice;
use serde_json::json;
use tokio::sync::watch;

use super::*;
use crate::engine::{CallFuture, CallOp, PortFuture, StopFuture, refused};

const WAIT: Duration = Duration::from_secs(5);

struct Port {
    next: AtomicU64,
    registered: Mutex<Vec<EngineAccount>>,
    unregistered: Mutex<Vec<EngineAccount>>,
    hold: watch::Sender<bool>,
    panics: AtomicBool,
}

impl Port {
    fn new() -> Arc<Port> {
        Arc::new(Port {
            next: AtomicU64::new(0),
            registered: Mutex::new(Vec::new()),
            unregistered: Mutex::new(Vec::new()),
            hold: watch::Sender::new(false),
            panics: AtomicBool::new(false),
        })
    }

    fn unregistered(&self) -> Vec<EngineAccount> {
        self.unregistered.lock().unwrap().clone()
    }
}

impl SipPort for Port {
    fn register(&self, _: AccountConfig) -> PortFuture<'_, EngineAccount> {
        Box::pin(async move {
            let mut open = self.hold.subscribe();
            let _ = open.wait_for(|held| !held).await;
            assert!(!self.panics.load(Ordering::SeqCst), "engine adapter fault");
            let account = EngineAccount(self.next.fetch_add(1, Ordering::SeqCst) + 1);
            self.registered.lock().unwrap().push(account);
            Ok(account)
        })
    }

    fn update(&self, _: EngineAccount, _: AccountConfig) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn unregister(&self, account: EngineAccount) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.unregistered.lock().unwrap().push(account);
            Ok(())
        })
    }

    fn route_audio(&self, _: hail_sip::AudioRole, _: &AudioDevice) -> Result<(), EngineError> {
        Ok(())
    }

    fn snapshot(&self) -> PortFuture<'_, EngineView> {
        Box::pin(async { Ok(EngineView::default()) })
    }

    fn submit(&self, _: CallOp) -> CallFuture {
        refused(EngineError::Stopped)
    }

    fn network_changed(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn audio_session(&self, _: bool) -> PortFuture<'static, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn shutdown(&self) -> StopFuture {
        Box::pin(async {})
    }
}

fn line(pins: bool) -> Line {
    let mut server = json!({ "id": "pbx", "domain": "pbx.example" });
    if pins {
        server["ca_pins"] = json!([format!("sha256:{}=", "A".repeat(43))]);
    }
    let account: Account = serde_json::from_value(json!({
        "id": "line-1", "aor": "sip:alice@pbx.example", "credential_mode": "static",
        "sip_server": server
    }))
    .unwrap();
    Line {
        account,
        policy: hail_core::provisioning::LinePolicy::default(),
    }
}

fn credentials() -> SipCredentials {
    SipCredentials {
        auth_user: "alice".to_owned(),
        password: ProtoSecret::new("line-pass-0042"),
        realm: None,
    }
}

async fn settle<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, work)
        .await
        .expect("the line operation did not finish")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_apply_still_leaves_its_line_removable() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    port.hold.send_replace(true);
    let line = line(false);
    let pending = lines.apply("line-1", &line, credentials());
    drop(pending);
    let removed = lines.remove("line-1");
    port.hold.send_replace(false);
    settle(removed).await.unwrap();
    assert_eq!(port.unregistered(), vec![EngineAccount(1)]);
    assert!(lines.view().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_the_engine_cannot_honour_takes_the_old_registration_away() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    settle(lines.apply("line-1", &line(false), credentials()))
        .await
        .unwrap();
    let refused = settle(lines.apply("line-1", &line(true), credentials())).await;
    assert!(refused.is_err());
    assert_eq!(port.unregistered(), vec![EngineAccount(1)]);
    assert!(lines.view().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_registration_seen_before_the_reply_is_kept_for_the_line() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    lines.note(EngineAccount(1), LineRegistration::Registered);
    settle(lines.apply("line-1", &line(false), credentials()))
        .await
        .unwrap();
    let view = lines.view();
    let info = view.get("line-1").unwrap();
    assert_eq!(info.registration, Some(LineRegistration::Registered));
    assert_eq!(info.aor, "sip:alice@pbx.example");
    assert_eq!(info.dial_port, None);
    assert_eq!(info.auth_user.as_deref(), Some("alice"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_dials_on_its_registrar_port_also_through_an_outbound_proxy() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    let mut direct = line(false);
    direct.account.sip_server.port = Some(5062);
    let mut proxied = direct.clone();
    proxied.account.sip_server.outbound_proxy = Some("proxy.example:5070".to_owned());
    for (key, line) in [("direct", &direct), ("proxied", &proxied)] {
        settle(lines.apply(key, line, credentials())).await.unwrap();
    }
    let view = lines.view();
    assert_eq!(view["direct"].dial_port, Some(5062));
    assert_eq!(view["proxied"].dial_port, Some(5062));
}

fn edge_line(uri: &str, pbx_port: Option<u16>) -> Line {
    let mut edge = line(false);
    edge.account.sip_server.port = pbx_port;
    edge.account.credential_mode = CredentialMode::Edge;
    edge.account.edge = Some(Edge {
        uri: uri.to_owned(),
    });
    edge
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edge_line_dials_on_the_port_of_its_pbx_never_the_edge() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    let cases = [
        ("edge-port", "sips:edge.example:5061", Some(5070)),
        ("edge-bare", "sips:edge.example", Some(5070)),
        ("pbx-bare", "sips:edge.example:5061", None),
    ];
    for (key, uri, pbx_port) in cases {
        settle(lines.apply(key, &edge_line(uri, pbx_port), credentials()))
            .await
            .unwrap();
    }
    let view = lines.view();
    for (key, _, pbx_port) in cases {
        assert_eq!(view[key].aor, "sip:alice@pbx.example", "{key}");
        assert_eq!(view[key].dial_port, pbx_port, "{key}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panicking_engine_fails_the_line_and_the_next_one_still_works() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    port.panics.store(true, Ordering::SeqCst);
    let failed = settle(lines.apply("line-1", &line(false), credentials())).await;
    assert_eq!(failed, Err(EngineFailure(ADAPTER_STOPPED.to_owned())));
    port.panics.store(false, Ordering::SeqCst);
    settle(lines.apply("line-1", &line(false), credentials()))
        .await
        .unwrap();
    assert_eq!(lines.view().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_snapshot_resets_only_the_lines_nothing_was_heard_from_since_it_was_asked() {
    let port = Port::new();
    let lines = Lines::new(port.clone(), Handle::current());
    for key in ["line-1", "line-2"] {
        settle(lines.apply(key, &line(false), credentials()))
            .await
            .unwrap();
    }
    let mark = lines.mark();
    lines.note(EngineAccount(1), LineRegistration::Registering);
    let view = EngineView {
        accounts: vec![(EngineAccount(1), Some(LineRegistration::Registered))],
        ..EngineView::default()
    };
    lines.reconcile(&view, mark);
    let registration = |key: &str| lines.view().get(key).unwrap().registration.clone();
    assert_eq!(registration("line-1"), Some(LineRegistration::Registering));
    assert_eq!(
        registration("line-2"),
        Some(LineRegistration::Failed(RegistrationFault {
            kind: FaultKind::Other,
            status: None,
            text: None,
        }))
    );
    lines.reconcile(&view, lines.mark());
    assert_eq!(registration("line-1"), Some(LineRegistration::Registered));
}
