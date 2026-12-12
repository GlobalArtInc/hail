use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::sip::{self, Message};
use crate::wav;
use crate::world::{Log, Pbx, World};

pub const SOURCE_HZ: f64 = 440.0;

pub struct FarEnd {
    child: Child,
    stdin: Option<ChildStdin>,
    log: Log,
    rx: PathBuf,
}

fn without_status(mut part: &str) -> &str {
    while part.starts_with("[0:") {
        match part.find("(bit/s)") {
            Some(at) => part = part[at + "(bit/s)".len()..].trim_start(),
            None => return "",
        }
    }
    part
}

fn is_library_noise(part: &str) -> bool {
    part.strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
        .is_some_and(|(stamp, tail)| {
            !stamp.is_empty()
                && stamp.chars().all(|c| c.is_ascii_digit())
                && tail.starts_with("sa: ")
        })
}

fn pump(reader: impl std::io::Read + Send + 'static, log: Log) {
    thread::spawn(move || {
        for raw in BufReader::new(reader).lines().map_while(Result::ok) {
            let cleaned = sip::clean(&raw);
            let mut text = log.lock().unwrap();
            if cleaned.is_empty() {
                text.push('\n');
            }
            for part in cleaned.split('\r') {
                let part = without_status(part);
                if !part.trim().is_empty() && !is_library_noise(part) {
                    text.push_str(part);
                    text.push('\n');
                }
            }
        }
    });
}

impl FarEnd {
    pub fn start(world: &mut World, pbx: Pbx, user: &str, mediaenc: Option<&str>) -> FarEnd {
        let config = world.work.private_dir(&format!("baresip-{user}"));
        let rx = world.work.private_dir(&format!("rx-{user}"));
        let source = world.settings.interop_dir.join("baresip/interop.config");
        std::fs::copy(&source, config.join("config")).expect("baresip configuration");
        let mut account = format!(
            "<sip:{user}@{host};transport=tls>;auth_pass=test-{user};outbound=\"sip:{host}:{port};transport=tls\";regint=60;answermode=auto",
            host = pbx.host(),
            port = pbx.tls_port()
        );
        if let Some(mediaenc) = mediaenc {
            account.push_str(&format!(";mediaenc={mediaenc}"));
        }
        std::fs::write(config.join("accounts"), format!("{account}\n")).expect("baresip accounts");
        let name = world.unique_name(&format!("far-{user}"));
        let settings = world.settings.clone();
        let mut child = Command::new("podman")
            .args(["run", "--interactive", "--rm", "--name", &name])
            .args(["--network", &settings.network])
            .arg("--volume")
            .arg(format!("{}:/etc/baresip:ro", config.display()))
            .arg("--volume")
            .arg(format!("{}:/certs/ca.pem:ro", settings.ca.display()))
            .arg("--volume")
            .arg(format!("{}:/rx", rx.display()))
            .arg(&settings.image)
            .args(["-c", "-s", "-T"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("podman run for baresip");
        let stdin = child.stdin.take();
        let log: Log = Arc::new(Mutex::new(String::new()));
        pump(child.stdout.take().expect("stdout"), Arc::clone(&log));
        pump(child.stderr.take().expect("stderr"), Arc::clone(&log));
        world.watch(&format!("baresip-{user}"), &name, Arc::clone(&log));
        let far = FarEnd {
            child,
            stdin,
            log,
            rx: rx.join("rx.wav"),
        };
        let registered = format!("{user}@{}: (prio 0)", pbx.host());
        world.eventually("the baresip far end to register", || {
            far.text()
                .lines()
                .any(|line| line.contains(&registered) && line.contains(" 200 OK"))
                .then_some(())
        });
        far
    }

    pub fn text(&self) -> String {
        self.log.lock().unwrap().clone()
    }

    pub fn mark(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    pub fn text_since(&self, mark: usize) -> String {
        self.log.lock().unwrap()[mark..].to_owned()
    }

    pub fn messages_since(&self, mark: usize) -> Vec<Message> {
        sip::messages(&self.text_since(mark))
    }

    pub fn command(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        stdin.write_all(line.as_bytes()).expect("write to baresip");
        stdin.write_all(b"\n").expect("write to baresip");
        stdin.flush().expect("flush to baresip");
    }

    pub fn dial(&mut self, uri: &str) {
        self.command(&format!("/dial {uri}"));
    }

    pub fn hangup(&mut self) {
        self.command("/hangup");
    }

    pub fn established(&self, since: usize) -> usize {
        self.text_since(since)
            .lines()
            .filter(|line| line.contains("Call established:"))
            .count()
    }

    pub fn hangups_seen(&self, since: usize) -> usize {
        self.messages_since(since)
            .iter()
            .filter(|message| message.is_request("BYE"))
            .count()
    }

    pub fn digits(&self, since: usize) -> String {
        let mut digits = String::new();
        for line in self.text_since(since).lines() {
            if let Some(rest) = line.split("received in-band DTMF event: '").nth(1)
                && line.contains("(end=1)")
                && let Some(digit) = rest.chars().next()
            {
                digits.push(digit);
            } else if let Some(rest) = line.split("received SIP INFO DTMF: '").nth(1)
                && let Some(digit) = rest.chars().next()
            {
                digits.push(digit);
            }
        }
        digits
    }

    pub fn dtmf_carrier(&self, since: usize) -> &'static str {
        let text = self.text_since(since);
        if text.contains("received SIP INFO DTMF") {
            "SIP INFO"
        } else if text.contains("received in-band DTMF event") {
            "RFC 4733"
        } else {
            "none"
        }
    }

    pub fn received(&self) -> Option<wav::Audio> {
        wav::Audio::read(&self.rx)
    }

    pub fn stop(mut self) {
        self.command("/quit");
        self.stdin = None;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for FarEnd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
