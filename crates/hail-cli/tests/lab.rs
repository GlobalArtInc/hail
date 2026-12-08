mod support;

use serde_json::{Value, json};
use support::Run;

const HOST_ENV: &str = "HAIL_SIP_LAB_HOST";
const CA_ENV: &str = "HAIL_SIP_LAB_CA";
const DEFAULT_HOST: &str = "asterisk.lab";
const DEFAULT_CA: &str = "/certs/ca.pem";

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

struct Peer {
    run: Run,
    state: Value,
    next_id: u32,
}

impl Peer {
    fn start(ca: &str) -> Peer {
        let mut run = Run::start_with("memory", &["--sip-ca", ca]);
        let first = run.next();
        assert_eq!(first["type"], "snapshot");
        Peer {
            state: first["state"].clone(),
            run,
            next_id: 0,
        }
    }

    fn until(&mut self, wanted: impl Fn(&Value) -> bool) {
        while !wanted(&self.state) {
            let message = self.run.next();
            if message["type"] == "slice" {
                let name = message["slice"].as_str().unwrap().to_owned();
                self.state[name] = message["value"].clone();
            }
        }
    }

    fn ask(&mut self, cmd: &str, args: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id.to_string();
        self.run
            .send(&json!({ "id": id, "cmd": cmd, "args": args }).to_string());
        loop {
            let result = self.run.next_result();
            if result["id"] == id {
                assert_eq!(result["ok"], true, "{cmd}: {result}");
                return result["value"].clone();
            }
        }
    }

    fn register(&mut self, host: &str, number: &str) -> Value {
        self.until(|state| state["manualPolicy"] == "allow");
        let created = self.ask(
            "manual_create",
            json!({
                "username": number, "domain": host, "transport": "tls",
                "srtp": "optional", "password": format!("test-{number}")
            }),
        );
        self.until(|state| state["accounts"][0]["status"] == "registered");
        created["id"].clone()
    }

    fn first_call(&self) -> Value {
        self.state["calls"][0]["id"].clone()
    }
}

#[test]
#[ignore = "manual: needs the lab Asterisk of scripts/sip-lab-tests.sh up, reachable as HAIL_SIP_LAB_HOST (default asterisk.lab) with its CA file in HAIL_SIP_LAB_CA (default /certs/ca.pem)"]
fn one_hail_cli_calls_another_through_the_lab_pbx() {
    let host = setting(HOST_ENV, DEFAULT_HOST);
    let ca = setting(CA_ENV, DEFAULT_CA);
    let mut caller = Peer::start(&ca);
    let mut callee = Peer::start(&ca);
    let account = caller.register(&host, "1001");
    callee.register(&host, "1002");
    caller.ask(
        "call_dial",
        json!({ "accountId": account, "target": "1002" }),
    );
    callee.until(|state| state["calls"][0]["phase"] == "incoming");
    let incoming = callee.first_call();
    callee.ask("call_answer", json!({ "callId": incoming }));
    caller.until(|state| state["calls"][0]["phase"] == "established");
    callee.until(|state| state["calls"][0]["phase"] == "established");
    let placed = caller.first_call();
    caller.ask("call_hangup", json!({ "callId": placed }));
    caller.until(|state| state["calls"] == json!([]));
    callee.until(|state| state["calls"] == json!([]));
    for mut peer in [caller, callee] {
        peer.run.send(r#"{"cmd":"shutdown"}"#);
        let (status, _, _) = peer.run.finish();
        assert_eq!(status.code(), Some(0));
    }
}
