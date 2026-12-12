use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::settings::Settings;

pub struct Cli {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<(Instant, String)>,
    state: Value,
    next_id: u32,
    closed: bool,
    changed: Instant,
    wait: Duration,
    container: String,
    pub label: String,
}

impl Cli {
    pub fn start(settings: &Settings, label: &str, data: &Path, audio: &Path) -> Cli {
        let container = format!("hail-e2e-cli-{label}-{}", std::process::id());
        let mut child = Command::new("podman")
            .args(["run", "--interactive", "--rm", "--name", &container])
            .arg("--network")
            .arg(format!("container:{}", settings.server_container))
            .arg("--volume")
            .arg(format!("{}:/target:ro", settings.cli_volume))
            .arg("--volume")
            .arg(format!("{}:/certs/ca.pem:ro", settings.ca.display()))
            .arg("--volume")
            .arg(format!("{}:/audio", audio.display()))
            .arg("--volume")
            .arg(format!("{}:/data", data.display()))
            .args(["--entrypoint", &settings.cli_path, &settings.image])
            .args(["run", "--secret-store", "memory", "--audio", "files:/audio"])
            .args(["--data-dir", "/data", "--sip-ca", "/certs/ca.pem"])
            .arg("--allow-loopback-http")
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
                if sender.send((Instant::now(), line)).is_err() {
                    break;
                }
            }
        });
        let log = settings.report_dir.join(format!("hail-cli-{label}.log"));
        thread::spawn(move || {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .expect("hail-cli log file");
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = writeln!(file, "{line}");
            }
        });
        let mut cli = Cli {
            child,
            stdin,
            lines,
            state: Value::Null,
            next_id: 0,
            closed: false,
            changed: Instant::now(),
            wait: settings.wait,
            container,
            label: label.to_owned(),
        };
        cli.wait_for("the first snapshot", |state| state["core"] != Value::Null);
        cli
    }

    pub fn state(&self) -> &Value {
        &self.state
    }

    fn apply(&mut self, at: Instant, message: &Value) {
        match message["type"].as_str() {
            Some("snapshot") => self.state = message["state"].clone(),
            Some("slice") => {
                if let Some(name) = message["slice"].as_str() {
                    self.state[name] = message["value"].clone();
                }
            }
            _ => return,
        }
        self.changed = at;
    }

    fn next_line(&mut self, deadline: Instant) -> Option<(Instant, Value)> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.lines.recv_timeout(left) {
            Ok((at, line)) => Some((
                at,
                serde_json::from_str(&line).unwrap_or_else(|_| {
                    panic!("{}: hail-cli wrote a line that is not JSON", self.label)
                }),
            )),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                self.closed = true;
                None
            }
        }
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
                    .map(|call| json!({ "id": call["id"], "phase": call["phase"], "ending": call["ending"] }))
                    .collect()
            })
            .unwrap_or_default();
        format!(
            "session {}, sign-in step {}, accounts {:?}, calls {}, last failure {}",
            self.state["session"],
            self.state["signIn"]["step"],
            accounts,
            Value::Array(calls),
            self.state["lastCallFailure"]
        )
    }

    pub fn wait_for_within(
        &mut self,
        what: &str,
        limit: Duration,
        wanted: impl Fn(&Value) -> bool,
    ) -> Instant {
        let deadline = Instant::now() + limit;
        while !wanted(&self.state) {
            match self.next_line(deadline) {
                Some((arrived, message)) => self.apply(arrived, &message),
                None => {
                    let reason = if self.closed {
                        "hail-cli closed its output while".to_owned()
                    } else {
                        format!("timed out after {limit:?}")
                    };
                    panic!(
                        "{}: {reason} waiting for {what}; {}",
                        self.label,
                        self.brief()
                    );
                }
            }
        }
        self.changed
    }

    pub fn wait_for(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) -> Instant {
        self.wait_for_within(what, self.wait, wanted)
    }

    pub fn ask(&mut self, cmd: &str, args: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id.to_string();
        self.send(&json!({ "id": id, "cmd": cmd, "args": args }).to_string());
        let deadline = Instant::now() + self.wait;
        loop {
            let Some((at, message)) = self.next_line(deadline) else {
                panic!(
                    "{}: no answer to {cmd} within {:?}; {}",
                    self.label,
                    self.wait,
                    self.brief()
                );
            };
            self.apply(at, &message);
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

    pub fn sign_in(&mut self, address: &str, username: &str, password: &str) {
        self.must("signin_discover", json!({ "address": address }));
        self.wait_for("the sign-in methods or the password step", |state| {
            matches!(
                state["signIn"]["step"].as_str(),
                Some("methods" | "challenge")
            ) && state["signIn"]["busy"] == false
        });
        if self.state["signIn"]["step"] == "methods" {
            self.must("signin_choose_method", json!({ "methodId": "local" }));
            self.wait_for("the password step", |state| {
                state["signIn"]["step"] == "challenge" && state["signIn"]["busy"] == false
            });
        }
        self.answer(username, password);
    }

    pub fn answer(&mut self, username: &str, password: &str) {
        let step = self.state["signIn"]["challenge"]["stepId"]
            .as_str()
            .expect("step id")
            .to_owned();
        self.must(
            "signin_answer",
            json!({ "stepId": step, "values": { "username": username, "password": password } }),
        );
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
        }
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = Command::new("podman")
            .args(["rm", "--force", "--time", "1", &self.container])
            .output();
    }
}
