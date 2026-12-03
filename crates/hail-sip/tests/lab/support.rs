use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hail_sip::{
    AccountConfig, AudioConfig, EngineConfig, Secret, SrtpMode, TlsPolicy, TlsTrust, Transport,
};

static LAB: Mutex<()> = Mutex::new(());
static UNIQUE: AtomicUsize = AtomicUsize::new(0);

pub(crate) const OWNER: &str = "1001";
const OWNER_PASSWORD: &str = "test-1001";
pub(crate) const EVENT_WAIT: Duration = Duration::from_secs(40);
const SIPP_PORT: &str = "15060";
const UAS_PORT: u16 = 15070;
pub(crate) const FAR_END: &str = "1003";
const UAS_START: Duration = Duration::from_secs(10);

pub(crate) struct Lab {
    pub(crate) host: String,
    pub(crate) container: String,
    pub(crate) ca: PathBuf,
    pub(crate) sipp: String,
    pub(crate) scenarios: PathBuf,
    pub(crate) fixtures: PathBuf,
    pub(crate) work: PathBuf,
}

impl Lab {
    pub(crate) fn new() -> Lab {
        let setting =
            |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
        let work = std::env::temp_dir().join(format!(
            "hail-sip-lab-{}-{}",
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&work).expect("work directory");
        Lab {
            host: setting("HAIL_SIP_LAB_HOST", "asterisk.lab"),
            container: setting("HAIL_SIP_LAB_CONTAINER", "hail-interop-asterisk"),
            ca: setting("HAIL_SIP_LAB_CA", "/certs/ca.pem").into(),
            sipp: setting("HAIL_SIP_LAB_SIPP", "sipp"),
            scenarios: setting("HAIL_SIP_LAB_SCENARIOS", "/scenarios").into(),
            fixtures: setting("HAIL_SIP_LAB_FIXTURES", "/fixtures").into(),
            work,
        }
    }

    pub(crate) fn config(&self, trust: TlsTrust, policy: TlsPolicy) -> EngineConfig {
        let source = self.work.join("source.wav");
        write_tone(&source);
        let mut config = EngineConfig::default();
        config.user_agent = "Hail-Lab-Test".to_owned();
        config.tls_trust = trust;
        config.tls_policy = policy;
        config.audio = AudioConfig::Files {
            source,
            sink: self.sink(),
        };
        config
    }

    pub(crate) fn trusted(&self) -> EngineConfig {
        self.config(
            TlsTrust::CaFiles(vec![self.ca.clone()]),
            TlsPolicy::VerifyServer,
        )
    }

    pub(crate) fn sink(&self) -> PathBuf {
        self.work.join("sink.wav")
    }

    pub(crate) fn account(&self, transport: Transport) -> AccountConfig {
        let mut account = AccountConfig::new(
            format!("sip:{OWNER}@{}", self.host),
            Secret::new(OWNER_PASSWORD),
        );
        account.transport = transport;
        account.register_expires = 120;
        match transport {
            Transport::Tls => account.port = Some(5061),
            _ => {
                account.port = Some(5060);
                account.srtp = SrtpMode::Off;
            }
        }
        account
    }

    pub(crate) fn target(&self, extension: &str, transport: Transport) -> String {
        let port = if transport == Transport::Tls {
            5061
        } else {
            5060
        };
        format!("sip:{extension}@{}:{port}", self.host)
    }

    pub(crate) fn sipp(&self, scenario: &Path, users: &str, service: &str) -> Sipp {
        let run = self
            .work
            .join(format!("sipp-{}", UNIQUE.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&run).expect("sipp directory");
        let mut command = Command::new(&self.sipp);
        command
            .current_dir(&run)
            .arg(format!("{}:5060", self.host))
            .arg("-sf")
            .arg(scenario)
            .arg("-inf")
            .arg(self.fixtures.join(users))
            .args(["-key", "domain", &self.host, "-s", service])
            .args(["-m", "1", "-t", "u1", "-p", SIPP_PORT])
            .args([
                "-timeout",
                "45s",
                "-timeout_error",
                "-nostdin",
                "-trace_err",
                "-trace_msg",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("sipp starts");
        Sipp {
            handle: std::thread::spawn(move || child.wait_with_output()),
            run,
        }
    }

    pub(crate) fn sipp_uas(&self, scenario: &str, calls: usize, keys: &[(&str, &str)]) -> FarEnd {
        let run = self
            .work
            .join(format!("sipp-{}", UNIQUE.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&run).expect("sipp directory");
        let ip = runner_ip(self);
        let mut command = Command::new(&self.sipp);
        command
            .current_dir(&run)
            .arg("-sf")
            .arg(self.fixture(scenario))
            .args(["-s", "far", "-i", &ip.to_string(), "-mi", &ip.to_string()])
            .args(["-p", &UAS_PORT.to_string(), "-t", "u1"])
            .args(["-m", &calls.to_string()])
            .args([
                "-timeout",
                "90s",
                "-timeout_error",
                "-nostdin",
                "-trace_err",
                "-trace_msg",
            ]);
        for (key, value) in keys {
            command.args(["-key", key, value]);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("sipp starts");
        let sipp = Sipp {
            handle: std::thread::spawn(move || child.wait_with_output()),
            run,
        };
        let deadline = Instant::now() + UAS_START;
        while !udp_listening(UAS_PORT) {
            if sipp.handle.is_finished() || Instant::now() >= deadline {
                let report = sipp.finish().err().unwrap_or_default();
                panic!("the SIPp far end did not start listening: {report}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        FarEnd {
            sipp,
            uri: format!("sip:far@{ip}:{UAS_PORT}"),
        }
    }

    pub(crate) fn scenario(&self, name: &str) -> PathBuf {
        self.scenarios.join(name)
    }

    pub(crate) fn fixture(&self, name: &str) -> PathBuf {
        self.fixtures.join(name)
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if std::fs::remove_dir_all(&self.work).is_err() {
            eprintln!("could not remove {}", self.work.display());
        }
    }
}

pub(crate) struct Sipp {
    pub(crate) handle: JoinHandle<std::io::Result<Output>>,
    pub(crate) run: PathBuf,
}

pub(crate) struct FarEnd {
    pub(crate) sipp: Sipp,
    pub(crate) uri: String,
}

impl FarEnd {
    pub(crate) fn trace(self) -> (Result<(), String>, String) {
        let run = self.sipp.run.clone();
        let outcome = self.sipp.finish();
        (outcome, messages(&run))
    }

    pub(crate) fn complete(self) -> String {
        let (outcome, trace) = self.trace();
        outcome.unwrap_or_else(|report| panic!("the SIPp far end failed: {report}"));
        trace
    }
}

pub(crate) fn udp_listening(port: u16) -> bool {
    let suffix = format!(":{port:04X}");
    ["/proc/net/udp", "/proc/net/udp6"].iter().any(|table| {
        std::fs::read_to_string(table).is_ok_and(|text| {
            text.lines().skip(1).any(|line| {
                line.split_whitespace()
                    .nth(1)
                    .is_some_and(|local| local.ends_with(&suffix))
            })
        })
    })
}

pub(crate) fn messages(run: &Path) -> String {
    std::fs::read_dir(run)
        .expect("sipp directory")
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with("_messages.log")
        })
        .map(|entry| std::fs::read_to_string(entry.path()).expect("sipp message log"))
        .collect()
}

impl Sipp {
    pub(crate) fn finish(self) -> Result<(), String> {
        let output = self
            .handle
            .join()
            .expect("sipp waiter thread")
            .expect("sipp output");
        if output.status.success() {
            return Ok(());
        }
        let mut report = format!("sipp exited with {}\n", output.status);
        for entry in std::fs::read_dir(&self.run)
            .expect("sipp directory")
            .flatten()
        {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with("_errors.log") {
                report.push_str(&text);
            } else if name.ends_with("_messages.log") {
                for line in text.lines().filter(|line| line.starts_with("SIP/2.0")) {
                    report.push_str(line);
                    report.push('\n');
                }
            }
        }
        Err(report)
    }
}

pub(crate) fn exclusive() -> MutexGuard<'static, ()> {
    LAB.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_time()
        .build()
        .expect("tokio runtime")
        .block_on(future)
}

pub(crate) fn write_tone(path: &Path) {
    let rate = 8_000u32;
    let samples = rate * 60;
    let data_len = samples * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for n in 0..samples {
        let phase = 2.0 * std::f64::consts::PI * 440.0 * f64::from(n) / f64::from(rate);
        let sample = (phase.sin() * 8_000.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, wav).expect("write tone");
}

pub(crate) fn loud_samples(path: &Path) -> usize {
    let wav = std::fs::read(path).expect("sink file");
    let start = wav
        .windows(4)
        .position(|window| window == b"data")
        .map(|at| at + 8)
        .expect("data chunk");
    let (samples, _) = wav[start..].as_chunks::<2>();
    samples
        .iter()
        .filter(|pair| i16::from_le_bytes(**pair).unsigned_abs() > 2_000)
        .count()
}

pub(crate) fn runner_ip(lab: &Lab) -> IpAddr {
    let probe = UdpSocket::bind("0.0.0.0:0").expect("probe socket");
    probe
        .connect(lab_address(lab, 5060))
        .expect("route to the lab");
    probe.local_addr().expect("local address").ip()
}

pub(crate) fn lab_address(lab: &Lab, port: u16) -> SocketAddr {
    (lab.host.as_str(), port)
        .to_socket_addrs()
        .expect("resolve the lab host")
        .find(SocketAddr::is_ipv4)
        .expect("an IPv4 address for the lab host")
}

#[cfg(debug_assertions)]
pub(crate) fn allocated_blocks() -> usize {
    let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
    hail_sip_sys::allocated_blocks(&lease).expect("libre memory statistics are unavailable")
}
