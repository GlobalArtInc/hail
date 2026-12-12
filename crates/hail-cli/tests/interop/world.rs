use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::podman;
use crate::settings::Settings;
use crate::sip::{self, Message};

static COUNTER: AtomicU32 = AtomicU32::new(0);
const POLL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pbx {
    Asterisk,
    FreeSwitch,
    Kamailio,
}

impl Pbx {
    pub fn name(self) -> &'static str {
        match self {
            Pbx::Asterisk => "asterisk",
            Pbx::FreeSwitch => "freeswitch",
            Pbx::Kamailio => "kamailio",
        }
    }

    pub fn host(self) -> String {
        format!("{}.lab", self.name())
    }

    pub fn tls_port(self) -> u16 {
        match self {
            Pbx::Asterisk => 5061,
            Pbx::FreeSwitch => 5062,
            Pbx::Kamailio => 5063,
        }
    }

    pub fn container(self) -> String {
        format!("hail-interop-{}", self.name())
    }

    pub fn target(self, number: &str) -> String {
        format!(
            "sip:{number}@{}:{};transport=tls",
            self.host(),
            self.tls_port()
        )
    }

    pub fn proxy_only(self) -> bool {
        self == Pbx::Kamailio
    }
}

pub struct Trace {
    container: String,
    skip: (usize, usize),
}

impl Trace {
    fn read(container: &str) -> (String, String) {
        podman::logs(container)
            .unwrap_or_else(|error| panic!("the log of {container} cannot be read: {error}"))
    }

    pub fn start(pbx: Pbx) -> Trace {
        let container = pbx.container();
        let (out, err) = Trace::read(&container);
        Trace {
            skip: (out.lines().count(), err.lines().count()),
            container,
        }
    }

    pub fn text(&self) -> String {
        let (out, err) = Trace::read(&self.container);
        let mut text = out.lines().skip(self.skip.0).collect::<Vec<_>>().join("\n");
        text.push('\n');
        text.push_str(&err.lines().skip(self.skip.1).collect::<Vec<_>>().join("\n"));
        sip::clean(&text)
    }

    pub fn messages(&self) -> Vec<Message> {
        sip::messages(&self.text())
    }
}

pub struct Work {
    path: PathBuf,
}

impl Work {
    fn new() -> Work {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("hail-interop-{}-{unique}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&path)
            .expect("work directory");
        Work { path }
    }

    pub fn private_dir(&self, name: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&path)
            .expect("private directory");
        path
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub type Log = Arc<Mutex<String>>;

pub struct World {
    pub pbx: Pbx,
    pub settings: Settings,
    pub trace: Trace,
    pub work: Work,
    pub notes: Vec<String>,
    logs: Vec<(String, Log)>,
    containers: Vec<String>,
}

impl World {
    pub fn new(pbx: Pbx, settings: Settings) -> World {
        World {
            pbx,
            settings,
            trace: Trace::start(pbx),
            work: Work::new(),
            notes: Vec::new(),
            logs: Vec::new(),
            containers: Vec::new(),
        }
    }

    pub fn unique_name(&self, label: &str) -> String {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("hail-interop-t1-{}-{unique}-{label}", std::process::id())
    }

    pub fn watch(&mut self, label: &str, container: &str, log: Log) {
        self.logs.push((label.to_owned(), log));
        self.containers.push(container.to_owned());
    }

    pub fn artifacts(&self) -> Vec<(String, String)> {
        let mut files: Vec<(String, String)> = self
            .logs
            .iter()
            .map(|(label, log)| (format!("{label}.log"), sip::redact(&log.lock().unwrap())))
            .collect();
        files.push((
            format!("{}.log", self.pbx.name()),
            sip::redact(&self.trace.text()),
        ));
        files
    }

    pub fn eventually<T>(&self, what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + self.settings.wait;
        loop {
            if let Some(found) = probe() {
                return found;
            }
            if Instant::now() > deadline {
                panic!(
                    "timed out after {:?} waiting for {what}",
                    self.settings.wait
                );
            }
            sleep(POLL);
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for name in &self.containers {
            podman::remove(name);
        }
    }
}
