#![allow(dead_code)]

pub mod discovery;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

pub const WAIT: Duration = Duration::from_secs(30);
pub const LOOPBACK_WARNING: &str = "plain HTTP is allowed for loopback hosts";

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> TempDir {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("hail-cli-test-{}-{}", std::process::id(), unique));
        std::fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hail-cli"));
    command
        .env_remove("HAIL_SECRET_STORE")
        .env_remove("HAIL_AUDIO")
        .env_remove("HAIL_SIP_CA");
    command
}

pub fn audio_dir() -> TempDir {
    let dir = TempDir::new();
    std::fs::write(dir.path().join("source.wav"), b"").unwrap();
    dir
}

pub fn files_audio(dir: &TempDir) -> String {
    format!("files:{}", dir.path().display())
}

pub fn wait_for_exit(child: &mut Child) -> ExitStatus {
    wait_for_exit_while(child, || {})
}

pub fn wait_for_exit_while(child: &mut Child, mut each_turn: impl FnMut()) -> ExitStatus {
    let deadline = Instant::now() + WAIT;
    loop {
        each_turn();
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("hail-cli did not exit in time");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub fn once(arguments: &[&str]) -> Outcome {
    let output = command().args(arguments).output().unwrap();
    Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

pub struct Run {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Arc<Mutex<String>>,
    pub seen: Vec<String>,
    _dir: TempDir,
    _audio: TempDir,
}

impl Run {
    pub fn start(secret_store: &str) -> Run {
        Run::spawn(Some(secret_store), None, &[])
    }

    pub fn start_with(secret_store: &str, extra: &[&str]) -> Run {
        Run::spawn(Some(secret_store), None, extra)
    }

    pub fn spawn(secret_store: Option<&str>, environment: Option<&str>, extra: &[&str]) -> Run {
        let dir = TempDir::new();
        let audio = audio_dir();
        let mut run = command();
        run.arg("run")
            .args(["--audio", &files_audio(&audio)])
            .args(extra);
        if let Some(choice) = secret_store {
            run.args(["--secret-store", choice]);
        }
        if let Some(value) = environment {
            run.env("HAIL_SECRET_STORE", value);
        }
        let mut child = run
            .arg("--data-dir")
            .arg(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let logged = Arc::new(Mutex::new(String::new()));
        let sink = Arc::clone(&logged);
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                sink.lock().unwrap().push_str(&format!("{line}\n"));
            }
        });
        Run {
            child,
            stdin,
            lines,
            stderr: logged,
            seen: Vec::new(),
            _dir: dir,
            _audio: audio,
        }
    }

    pub fn data_dir(&self) -> &Path {
        self._dir.path()
    }

    pub fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    pub fn next(&mut self) -> Value {
        let line = match self.lines.recv_timeout(WAIT) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                panic!("no output line in time after {:?}", self.seen)
            }
            Err(RecvTimeoutError::Disconnected) => panic!("stdout ended"),
        };
        self.seen.push(line.clone());
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON: {line}"))
    }

    pub fn next_result(&mut self) -> Value {
        loop {
            let message = self.next();
            if message["type"] == "result" {
                return message;
            }
        }
    }

    pub fn finish(self) -> (ExitStatus, String, String) {
        let (status, stdout, stderr, _) = self.finish_keeping_dir();
        (status, stdout, stderr)
    }

    pub fn finish_keeping_dir(mut self) -> (ExitStatus, String, String, TempDir) {
        self.close_stdin();
        let status = wait_for_exit(&mut self.child);
        while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(500)) {
            self.seen.push(line);
        }
        thread::sleep(Duration::from_millis(100));
        let stderr = self.stderr.lock().unwrap().clone();
        (status, self.seen.join("\n"), stderr, self._dir)
    }
}

pub fn files_containing(root: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).unwrap() {
                pending.push(entry.unwrap().path());
            }
        } else if let Ok(bytes) = std::fs::read(&path)
            && bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        {
            found.push(path);
        }
    }
    found
}
