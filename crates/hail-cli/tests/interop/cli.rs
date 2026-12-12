use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::wav;
use crate::world::{Pbx, World};

pub const SOURCE_HZ: f64 = 1000.0;
pub const TARGET_HZ: f64 = 1500.0;

pub struct Cli {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    state: Value,
    next_id: u32,
    closed: bool,
    wait: Duration,
    audio: PathBuf,
    pub label: String,
}

impl Cli {
    pub fn start(world: &mut World, label: &str, trust_lab_ca: bool, hz: f64) -> Cli {
        let audio = world.work.private_dir(&format!("audio-{label}"));
        wav::write_tone(&audio.join("source.wav"), hz);
        let name = world.unique_name(label);
        let settings = world.settings.clone();
        let mut command = Command::new("podman");
        command
            .args(["run", "--interactive", "--rm", "--name", &name])
            .args(["--network", &settings.network])
            .arg("--volume")
            .arg(format!("{}:/target:ro", settings.cli_volume))
            .arg("--volume")
            .arg(format!("{}:/certs/ca.pem:ro", settings.ca.display()))
            .arg("--volume")
            .arg(format!("{}:/audio", audio.display()))
            .args(["--entrypoint", &settings.cli_path, &settings.image])
            .args(["run", "--secret-store", "memory", "--audio", "files:/audio"])
            .args(["--data-dir", "/tmp/hail-cli"]);
        if trust_lab_ca {
            command.args(["--sip-ca", "/certs/ca.pem"]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("podman run for hail-cli");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("stdout");
        let stderr = child.stderr.take().expect("stderr");
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let log = Arc::new(Mutex::new(String::new()));
        let sink = Arc::clone(&log);
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                sink.lock().unwrap().push_str(&format!("{line}\n"));
            }
        });
        world.watch(&format!("hail-cli-{label}"), &name, log);
        let mut cli = Cli {
            child,
            stdin,
            lines,
            state: Value::Null,
            next_id: 0,
            closed: false,
            wait: settings.wait,
            audio,
            label: label.to_owned(),
        };
        cli.wait_for("the first snapshot", |state| state["core"] != Value::Null);
        cli
    }

    pub fn sink(&self) -> PathBuf {
        self.audio.join("sink.wav")
    }

    fn apply(&mut self, message: &Value) {
        match message["type"].as_str() {
            Some("snapshot") => self.state = message["state"].clone(),
            Some("slice") => {
                if let Some(name) = message["slice"].as_str() {
                    self.state[name] = message["value"].clone();
                }
            }
            _ => {}
        }
    }

    fn next_line(&mut self, deadline: Instant) -> Option<Value> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.lines.recv_timeout(left) {
            Ok(line) => Some(serde_json::from_str(&line).unwrap_or_else(|_| {
                panic!("{}: hail-cli wrote a line that is not JSON", self.label)
            })),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                self.closed = true;
                None
            }
        }
    }

    fn give_up(&self, what: &str) -> ! {
        let reason = if self.closed {
            "hail-cli closed its output while".to_owned()
        } else {
            format!("timed out after {:?}", self.wait)
        };
        panic!("{}: {reason} {what}; {}", self.label, self.brief())
    }

    pub fn brief(&self) -> String {
        let accounts: Vec<&Value> = self.state["accounts"]
            .as_array()
            .map(|list| list.iter().map(|account| &account["status"]).collect())
            .unwrap_or_default();
        let calls: Vec<Value> = self.state["calls"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|call| {
                        json!({
                            "id": call["id"], "direction": call["direction"], "peer": call["peer"],
                            "phase": call["phase"], "media": call["media"], "ending": call["ending"],
                            "transfer": call["transfer"], "consultFor": call["consultFor"],
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        format!(
            "accounts {:?}, calls {}, last failure {}",
            accounts,
            Value::Array(calls),
            self.state["lastCallFailure"]
        )
    }

    pub fn wait_for(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) {
        let deadline = Instant::now() + self.wait;
        while !wanted(&self.state) {
            match self.next_line(deadline) {
                Some(message) => self.apply(&message),
                None => self.give_up(&format!("waiting for {what}")),
            }
        }
    }

    pub fn ask(&mut self, cmd: &str, args: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id.to_string();
        self.send(&json!({ "id": id, "cmd": cmd, "args": args }).to_string());
        let deadline = Instant::now() + self.wait;
        loop {
            let Some(message) = self.next_line(deadline) else {
                self.give_up(&format!("waiting for the answer to {cmd}"));
            };
            self.apply(&message);
            if message["type"] == "result" && message["id"] == id {
                return if message["ok"] == true {
                    Ok(message["value"].clone())
                } else {
                    Err(message["error"].as_str().unwrap_or("unknown").to_owned())
                };
            }
        }
    }

    pub fn must(&mut self, cmd: &str, args: Value) -> Value {
        match self.ask(cmd, args) {
            Ok(value) => value,
            Err(code) => panic!(
                "{}: {cmd} was refused with {code}; {}",
                self.label,
                self.brief()
            ),
        }
    }

    fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        stdin.write_all(line.as_bytes()).expect("write to hail-cli");
        stdin.write_all(b"\n").expect("write to hail-cli");
        stdin.flush().expect("flush to hail-cli");
    }

    pub fn create_account(&mut self, pbx: Pbx, number: &str, srtp: &str) -> String {
        self.wait_for("manual accounts to be allowed", |state| {
            state["manualPolicy"] == "allow"
        });
        let created = self.must(
            "manual_create",
            json!({
                "username": number, "domain": pbx.host(), "port": pbx.tls_port(),
                "transport": "tls", "srtp": srtp, "password": format!("test-{number}")
            }),
        );
        created["id"].as_str().expect("account id").to_owned()
    }

    pub fn register(&mut self, pbx: Pbx, number: &str, srtp: &str) -> String {
        let id = self.create_account(pbx, number, srtp);
        self.wait_for("the account to register", |state| {
            state["accounts"][0]["status"] == "registered"
        });
        id
    }

    pub fn calls(&self) -> Vec<Value> {
        self.state["calls"].as_array().cloned().unwrap_or_default()
    }

    pub fn dial(&mut self, account: &str, target: &str) -> String {
        let started = self.must(
            "call_dial",
            json!({ "accountId": account, "target": target }),
        );
        started["callId"].as_str().expect("call id").to_owned()
    }

    pub fn wait_phase(&mut self, id: &str, phase: &str) {
        let id = id.to_owned();
        self.wait_for(&format!("call {id} to be {phase}"), |state| {
            state["calls"].as_array().is_some_and(|list| {
                list.iter()
                    .any(|call| call["id"] == id && call["phase"] == phase)
            })
        });
    }

    pub fn wait_incoming(&mut self) -> String {
        self.wait_for("an incoming call", |state| {
            state["calls"]
                .as_array()
                .is_some_and(|list| list.iter().any(|call| call["phase"] == "incoming"))
        });
        self.calls()
            .into_iter()
            .find(|call| call["phase"] == "incoming")
            .and_then(|call| call["id"].as_str().map(str::to_owned))
            .expect("incoming call id")
    }

    pub fn wait_media(&mut self, id: &str, media: &str) {
        let id = id.to_owned();
        self.wait_for(&format!("call {id} media to be {media}"), |state| {
            state["calls"].as_array().is_some_and(|list| {
                list.iter()
                    .any(|call| call["id"] == id && call["media"] == media)
            })
        });
    }

    pub fn wait_no_calls(&mut self) {
        self.wait_for("every call to end", |state| state["calls"] == json!([]));
    }

    pub fn stop(mut self) -> Option<i32> {
        self.send(r#"{"cmd":"shutdown"}"#);
        self.stdin = None;
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for hail-cli") {
                return status.code();
            }
            if Instant::now() > deadline {
                return None;
            }
            while self
                .next_line(Instant::now() + Duration::from_millis(100))
                .is_some()
            {}
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
