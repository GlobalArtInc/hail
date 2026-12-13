use std::collections::VecDeque;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hail_core::diagnostics::{LogSink, RedactingMakeWriter, Redactor};
use tracing::{Level, Subscriber};
use tracing_subscriber::fmt::MakeWriter;

const QUEUE: usize = 1024;
const CONTROL_WAIT: Duration = Duration::from_secs(5);
const SEND_RETRY: Duration = Duration::from_millis(5);
const FOREIGN_SUBSCRIBER: &str =
    "hail-ffi: another tracing subscriber is installed in this process, so core logs go there";
const FILE_FAILED: &str = "hail-ffi: a record could not be written to the diagnostics log file";
const BACKLOG_RECORDS: usize = 256;
const BACKLOG_BYTES: usize = 256 * 1024;

#[uniffi::export(with_foreign)]
pub trait LogWriter: Send + Sync {
    fn write(&self, record: String);
}

enum Item {
    Record(String),
    Attach(Arc<dyn LogWriter>, u64),
    Detach(SyncSender<()>, u64),
}

pub(crate) fn guarded(work: impl FnOnce()) -> bool {
    catch_unwind(AssertUnwindSafe(work)).is_ok()
}

fn deliver(items: Receiver<Item>, dropped: Arc<AtomicU64>, active: Arc<AtomicU64>) {
    let mut writer: Option<(Arc<dyn LogWriter>, u64)> = None;
    while let Ok(item) = items.recv() {
        match item {
            Item::Attach(next, id) => writer = Some((next, id)),
            Item::Detach(done, id) => {
                if writer.as_ref().is_some_and(|(_, current)| *current == id) {
                    writer = None;
                }
                drop(done);
            }
            Item::Record(record) => {
                if writer
                    .as_ref()
                    .is_some_and(|(_, id)| *id != active.load(Ordering::Acquire))
                {
                    writer = None;
                }
                let Some((current, _)) = writer.as_ref() else {
                    continue;
                };
                let lost = dropped.swap(0, Ordering::Relaxed);
                let delivered = guarded(|| {
                    if lost > 0 {
                        current.write(format!(
                            "hail-ffi: {lost} log records were dropped because the log queue was full"
                        ));
                    }
                    current.write(record);
                });
                if !delivered {
                    writer = None;
                }
            }
        }
    }
}

struct FileLog {
    id: u64,
    writer: RedactingMakeWriter,
    reported: Arc<AtomicBool>,
}

#[derive(Default)]
struct Backlog {
    owner: Option<u64>,
    records: VecDeque<Vec<u8>>,
    bytes: usize,
    dropped: u64,
}

impl Backlog {
    fn push(&mut self, record: &[u8]) {
        self.records.push_back(record.to_vec());
        self.bytes += record.len();
        while self.records.len() > BACKLOG_RECORDS || self.bytes > BACKLOG_BYTES {
            let Some(oldest) = self.records.pop_front() else {
                break;
            };
            self.bytes -= oldest.len();
            self.dropped += 1;
        }
    }
}

#[derive(Default)]
struct FileState {
    file: Option<FileLog>,
    backlog: Backlog,
}

type FileSlot = Arc<Mutex<FileState>>;

fn write_entry(writer: &RedactingMakeWriter, record: &[u8]) -> bool {
    let before = writer.failed_records();
    let mut entry = writer.make_writer();
    let written = entry.write_all(record);
    drop(entry);
    written.is_ok() && writer.failed_records() == before
}

struct Sink {
    items: SyncSender<Item>,
    dropped: Arc<AtomicU64>,
    file: FileSlot,
}

impl Sink {
    fn write_file(&self, record: &[u8]) {
        let current = {
            let mut state = self.file.lock().unwrap_or_else(PoisonError::into_inner);
            match state.file.as_ref() {
                Some(file) => Some((file.writer.clone(), Arc::clone(&file.reported))),
                None => {
                    if state.backlog.owner.is_some() {
                        state.backlog.push(record);
                    }
                    None
                }
            }
        };
        let Some((writer, reported)) = current else {
            return;
        };
        if !write_entry(&writer, record) && !reported.swap(true, Ordering::AcqRel) {
            self.note(FILE_FAILED);
        }
    }

    fn note(&self, text: &str) {
        if self.items.try_send(Item::Record(text.to_owned())).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl LogSink for Sink {
    fn write_record(&self, record: &[u8]) -> io::Result<()> {
        self.write_file(record);
        let text = String::from_utf8_lossy(record)
            .trim_end_matches('\n')
            .to_owned();
        match self.items.try_send(Item::Record(text)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                Err(io::ErrorKind::WouldBlock.into())
            }
            Err(TrySendError::Disconnected(_)) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

fn subscriber(sink: Arc<dyn LogSink>) -> impl Subscriber + Send + Sync + 'static {
    tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_writer(RedactingMakeWriter::new(
            Arc::new(Redactor::default()),
            sink,
        ))
        .finish()
}

pub(crate) struct Pump {
    items: SyncSender<Item>,
    dropped: Arc<AtomicU64>,
    active: Arc<AtomicU64>,
    file: FileSlot,
    files: AtomicU64,
    wait: Duration,
}

impl Pump {
    fn start(wait: Duration) -> io::Result<Pump> {
        let (items, receiver) = mpsc::sync_channel(QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&dropped);
        let current = Arc::clone(&active);
        thread::Builder::new()
            .name("hail-ffi-log".to_owned())
            .spawn(move || deliver(receiver, counter, current))?;
        Ok(Pump {
            items,
            dropped,
            active,
            file: Arc::new(Mutex::new(FileState::default())),
            files: AtomicU64::new(0),
            wait,
        })
    }

    fn send_until(&self, mut item: Item, deadline: Instant) -> Result<(), TrySendError<()>> {
        loop {
            match self.items.try_send(item) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(TrySendError::Disconnected(())),
                Err(TrySendError::Full(back)) => {
                    if Instant::now() >= deadline {
                        return Err(TrySendError::Full(()));
                    }
                    item = back;
                    thread::sleep(SEND_RETRY);
                }
            }
        }
    }

    fn sink(&self) -> Arc<dyn LogSink> {
        Arc::new(Sink {
            items: self.items.clone(),
            dropped: Arc::clone(&self.dropped),
            file: Arc::clone(&self.file),
        })
    }

    fn attach_file(&'static self, writer: RedactingMakeWriter) -> FileAttached {
        let id = self.files.fetch_add(1, Ordering::AcqRel) + 1;
        let mut state = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let backlog = std::mem::take(&mut state.backlog);
        let mut written = true;
        if backlog.dropped > 0 {
            let lost = format!(
                "hail-ffi: {} earlier log records were dropped before the diagnostics log file opened\n",
                backlog.dropped
            );
            written &= write_entry(&writer, lost.as_bytes());
        }
        for record in &backlog.records {
            written &= write_entry(&writer, record);
        }
        state.file = Some(FileLog {
            id,
            writer,
            reported: Arc::new(AtomicBool::new(!written)),
        });
        drop(state);
        if !written {
            self.note(FILE_FAILED);
        }
        FileAttached { pump: self, id }
    }

    fn detach_file(&self, id: u64) {
        let mut state = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if state.file.as_ref().is_some_and(|file| file.id == id) {
            state.file = None;
        }
        state.backlog = Backlog::default();
    }

    fn keep_backlog(&self, owner: u64) {
        let mut state = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if state.file.is_none() {
            state.backlog = Backlog {
                owner: Some(owner),
                ..Backlog::default()
            };
        }
    }

    fn drop_backlog(&self, owner: Option<u64>) {
        let mut state = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if owner.is_none() || state.backlog.owner == owner {
            state.backlog = Backlog::default();
        }
    }

    fn attach(&'static self, writer: Arc<dyn LogWriter>) -> io::Result<Attached> {
        let id = self.active.fetch_add(1, Ordering::AcqRel) + 1;
        let deadline = Instant::now() + self.wait;
        self.send_until(Item::Attach(writer, id), deadline)
            .map_err(|error| match error {
                TrySendError::Full(()) => io::Error::from(io::ErrorKind::TimedOut),
                TrySendError::Disconnected(()) => io::Error::from(io::ErrorKind::BrokenPipe),
            })?;
        self.keep_backlog(id);
        Ok(Attached { pump: self, id })
    }

    fn note(&self, text: &str) {
        if self.items.try_send(Item::Record(text.to_owned())).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn detach(&self, id: u64) -> bool {
        let deadline = Instant::now() + self.wait;
        let (done, finished) = mpsc::sync_channel::<()>(0);
        let flushed = self.send_until(Item::Detach(done, id), deadline).is_ok()
            && matches!(
                finished.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                Err(RecvTimeoutError::Disconnected)
            );
        if !flushed {
            let _revoked =
                self.active
                    .compare_exchange(id, id + 1, Ordering::AcqRel, Ordering::Acquire);
        }
        flushed
    }
}

pub(crate) struct Attached {
    pump: &'static Pump,
    id: u64,
}

impl Drop for Attached {
    fn drop(&mut self) {
        self.pump.drop_backlog(Some(self.id));
        if !self.pump.detach(self.id) {
            self.pump
                .note("hail-ffi: the log writer did not finish in time and was detached");
        }
    }
}

pub(crate) struct FileAttached {
    pump: &'static Pump,
    id: u64,
}

impl Drop for FileAttached {
    fn drop(&mut self) {
        self.pump.detach_file(self.id);
    }
}

static PUMP: OnceLock<Pump> = OnceLock::new();
static INSTALLED: AtomicBool = AtomicBool::new(false);

fn global() -> io::Result<&'static Pump> {
    if let Some(pump) = PUMP.get() {
        return Ok(pump);
    }
    let started = Pump::start(CONTROL_WAIT)?;
    let pump = PUMP.get_or_init(|| started);
    let installed = tracing::subscriber::set_global_default(subscriber(pump.sink())).is_ok();
    INSTALLED.fetch_or(installed, Ordering::AcqRel);
    Ok(pump)
}

pub(crate) fn attach(writer: Arc<dyn LogWriter>) -> io::Result<Attached> {
    let pump = global()?;
    let attached = pump.attach(writer)?;
    if !INSTALLED.load(Ordering::Acquire) {
        pump.note(FOREIGN_SUBSCRIBER);
    }
    Ok(attached)
}

pub(crate) fn attach_file(writer: RedactingMakeWriter) -> io::Result<FileAttached> {
    Ok(global()?.attach_file(writer))
}

pub(crate) fn discard_backlog() {
    if let Some(pump) = PUMP.get() {
        pump.drop_backlog(None);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use hail_core::diagnostics::{BundleInfo, LOG_FILE};
    use hail_core::{Core, CoreConfig};

    use super::*;

    const DIGEST_RESPONSE: &str = "0f3d9c2a7b41e8865d0c1a2b3c4d5e6f";
    const URL_CODE: &str = "XyZ123secret";
    const CALLEE: &str = "79991234567";

    #[derive(Default)]
    struct Collect(Mutex<Vec<String>>);

    impl LogWriter for Collect {
        fn write(&self, record: String) {
            self.0.lock().unwrap().push(record);
        }
    }

    struct Panics;

    impl LogWriter for Panics {
        fn write(&self, _record: String) {
            panic!("the writer failed");
        }
    }

    struct Stuck {
        gate: Mutex<mpsc::Receiver<()>>,
        calls: AtomicU64,
    }

    impl LogWriter for Stuck {
        fn write(&self, _record: String) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let _released = self.gate.lock().unwrap().recv();
        }
    }

    fn leaked(wait: Duration) -> &'static Pump {
        Box::leak(Box::new(Pump::start(wait).unwrap()))
    }

    fn drained(pump: &Pump) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let (done, finished) = mpsc::sync_channel::<()>(0);
        pump.send_until(Item::Detach(done, 0), deadline).unwrap();
        assert!(matches!(
            finished.recv_timeout(deadline.saturating_duration_since(Instant::now())),
            Err(RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn records_reach_the_writer_redacted_and_in_order_before_detach_returns() {
        let pump = leaked(CONTROL_WAIT);
        let writer = Arc::new(Collect::default());
        let attached = pump
            .attach(Arc::clone(&writer) as Arc<dyn LogWriter>)
            .unwrap();
        tracing::subscriber::with_default(subscriber(pump.sink()), || {
            tracing::info!(
                url = "https://hail.example/cb?code=XyZ123secret&state=abc",
                "first"
            );
            tracing::info!("second");
            tracing::debug!("debug records stay out");
        });
        drop(attached);
        let records = writer.0.lock().unwrap().clone();
        assert_eq!(records.len(), 2, "{records:?}");
        assert!(records[0].contains("first"), "{records:?}");
        assert!(!records[0].contains("XyZ123secret"), "{records:?}");
        assert!(records[1].contains("second"), "{records:?}");
    }

    #[test]
    fn a_writer_that_panics_is_dropped_and_the_pump_keeps_running() {
        let pump = leaked(CONTROL_WAIT);
        let failing = pump.attach(Arc::new(Panics)).unwrap();
        pump.note("into the failing writer");
        drop(failing);
        let writer = Arc::new(Collect::default());
        let attached = pump
            .attach(Arc::clone(&writer) as Arc<dyn LogWriter>)
            .unwrap();
        pump.note("after the failure");
        drop(attached);
        assert_eq!(
            *writer.0.lock().unwrap(),
            vec!["after the failure".to_owned()]
        );
    }

    #[test]
    fn a_stuck_writer_is_detached_within_the_wait_and_gets_nothing_more() {
        let pump = leaked(Duration::from_millis(200));
        let (release, gate) = mpsc::channel();
        let stuck = Arc::new(Stuck {
            gate: Mutex::new(gate),
            calls: AtomicU64::new(0),
        });
        let attached = pump
            .attach(Arc::clone(&stuck) as Arc<dyn LogWriter>)
            .unwrap();
        pump.note("into the stuck writer");
        let deadline = Instant::now() + Duration::from_secs(10);
        while stuck.calls.load(Ordering::SeqCst) == 0 {
            assert!(
                Instant::now() < deadline,
                "the stuck writer was never called"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(stuck.calls.load(Ordering::SeqCst), 1);
        for _ in 0..=QUEUE {
            pump.note("behind the stuck writer");
        }
        let started = Instant::now();
        drop(attached);
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(release);
        drained(pump);
        let writer = Arc::new(Collect::default());
        let next = pump
            .attach(Arc::clone(&writer) as Arc<dyn LogWriter>)
            .unwrap();
        pump.note("after the stuck writer");
        drop(next);
        assert_eq!(stuck.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            writer.0.lock().unwrap().last().map(String::as_str),
            Some("after the stuck writer")
        );
    }

    fn contains(haystack: &[u8], needle: &str) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn records_reach_the_diagnostics_log_redacted_and_the_export_carries_them() {
        let dir = std::env::temp_dir().join(format!("hail-ffi-logs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let core = Core::start(CoreConfig::new(&dir)).unwrap();
        let diagnostics = core.diagnostics();
        let pump = leaked(CONTROL_WAIT);
        let file = pump.attach_file(diagnostics.open_log_writer().unwrap());
        tracing::subscriber::with_default(subscriber(pump.sink()), || {
            tracing::info!(
                url = %format!("https://hail.example/cb?code={URL_CODE}&state=abc"),
                "into the file"
            );
            tracing::info!(
                "Authorization: Digest username=\"alice\", response=\"{DIGEST_RESPONSE}\""
            );
            tracing::info!("dialling sip:+{CALLEE}@pbx.example");
        });
        drop(file);
        tracing::subscriber::with_default(subscriber(pump.sink()), || {
            tracing::info!("after the file was detached");
        });
        let logged = fs::read(diagnostics.log_dir().join(LOG_FILE)).unwrap();
        assert!(contains(&logged, "into the file"));
        assert!(contains(&logged, "dialling sip:+"));
        assert!(!contains(&logged, "after the file was detached"));
        for secret in [URL_CODE, DIGEST_RESPONSE, &CALLEE[..9]] {
            assert!(!contains(&logged, secret), "{secret} reached the log file");
        }
        let destination = dir.join("bundle.tar");
        diagnostics
            .export_bundle(&BundleInfo::new("0.1.0"), &destination)
            .await
            .unwrap();
        let bundle = fs::read(&destination).unwrap();
        assert!(contains(&bundle, "hail-diagnostics/logs/hail.log"));
        assert!(contains(&bundle, "into the file"));
        for secret in [URL_CODE, DIGEST_RESPONSE, &CALLEE[..9]] {
            assert!(!contains(&bundle, secret), "{secret} reached the bundle");
        }
        core.shutdown().await.unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    fn count(haystack: &[u8], needle: &str) -> usize {
        haystack
            .windows(needle.len())
            .filter(|window| *window == needle.as_bytes())
            .count()
    }

    fn position(haystack: &[u8], needle: &str) -> usize {
        haystack
            .windows(needle.len())
            .position(|window| window == needle.as_bytes())
            .unwrap_or_else(|| panic!("{needle} is missing"))
    }

    #[test]
    fn the_backlog_drops_the_oldest_records_past_its_count_and_byte_limits() {
        let mut backlog = Backlog::default();
        for _ in 0..=BACKLOG_RECORDS {
            backlog.push(b"r\n");
        }
        assert_eq!(backlog.records.len(), BACKLOG_RECORDS);
        assert_eq!(backlog.dropped, 1);
        let large = vec![b'x'; BACKLOG_BYTES / 2];
        for _ in 0..3 {
            backlog.push(&large);
        }
        assert!(backlog.bytes <= BACKLOG_BYTES);
        assert_eq!(backlog.records.len(), 2);
        assert_eq!(backlog.bytes, BACKLOG_BYTES);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn records_logged_before_the_file_attaches_reach_it_once_in_order_and_redacted() {
        let dir = std::env::temp_dir().join(format!("hail-ffi-backlog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let core = Core::start(CoreConfig::new(&dir)).unwrap();
        let diagnostics = core.diagnostics();
        let pump = leaked(CONTROL_WAIT);
        let attached = pump.attach(Arc::new(Collect::default())).unwrap();
        tracing::subscriber::with_default(subscriber(pump.sink()), || {
            for n in 0..BACKLOG_RECORDS {
                tracing::info!("filler {n:03}");
            }
            tracing::info!(
                url = %format!("https://hail.example/cb?code={URL_CODE}&state=abc"),
                "early one"
            );
            tracing::info!("early two");
        });
        {
            let state = pump.file.lock().unwrap();
            assert_eq!(state.backlog.records.len(), BACKLOG_RECORDS);
            assert!(state.backlog.bytes <= BACKLOG_BYTES);
        }
        let file = pump.attach_file(diagnostics.open_log_writer().unwrap());
        tracing::subscriber::with_default(subscriber(pump.sink()), || {
            tracing::info!("after the file attached");
        });
        drop(file);
        drop(attached);
        let logged = fs::read(diagnostics.log_dir().join(LOG_FILE)).unwrap();
        assert!(contains(&logged, "2 earlier log records were dropped"));
        assert!(!contains(&logged, "filler 001"));
        assert!(!contains(&logged, URL_CODE));
        for line in [
            "filler 002",
            "early one",
            "early two",
            "after the file attached",
        ] {
            assert_eq!(count(&logged, line), 1, "{line}");
        }
        assert!(position(&logged, "filler 255") < position(&logged, "early one"));
        assert!(position(&logged, "early one") < position(&logged, "early two"));
        assert!(position(&logged, "early two") < position(&logged, "after the file attached"));
        let destination = dir.join("bundle.tar");
        diagnostics
            .export_bundle(&BundleInfo::new("0.1.0"), &destination)
            .await
            .unwrap();
        let bundle = fs::read(&destination).unwrap();
        assert_eq!(count(&bundle, "early two"), 1);
        assert!(!contains(&bundle, URL_CODE));
        assert!(pump.file.lock().unwrap().backlog.records.is_empty());
        core.shutdown().await.unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    fn backlog_len(pump: &Pump) -> (usize, Option<u64>) {
        let state = pump.file.lock().unwrap();
        (state.backlog.records.len(), state.backlog.owner)
    }

    fn log(pump: &Pump, text: &str) {
        tracing::subscriber::with_default(subscriber(pump.sink()), || tracing::info!("{text}"));
    }

    #[test]
    fn the_backlog_ends_with_the_in_memory_writer_and_when_the_file_cannot_open() {
        let pump = leaked(CONTROL_WAIT);
        let attached = pump.attach(Arc::new(Collect::default())).unwrap();
        log(pump, "kept for the file");
        assert_eq!(backlog_len(pump).0, 1);
        drop(attached);
        assert_eq!(backlog_len(pump), (0, None));
        log(pump, "after the writer left");
        assert_eq!(backlog_len(pump), (0, None));

        let attached = pump.attach(Arc::new(Collect::default())).unwrap();
        log(pump, "kept until the open fails");
        assert_eq!(backlog_len(pump).0, 1);
        pump.drop_backlog(None);
        assert_eq!(backlog_len(pump), (0, None));
        log(pump, "after the failed open");
        assert_eq!(backlog_len(pump), (0, None));
        drop(attached);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_replayed_record_passes_the_diagnostics_redactor_on_its_own() {
        let dir = std::env::temp_dir().join(format!("hail-ffi-replay-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let core = Core::start(CoreConfig::new(&dir)).unwrap();
        let diagnostics = core.diagnostics();
        let pump = leaked(CONTROL_WAIT);
        let attached = pump.attach(Arc::new(Collect::default())).unwrap();
        let raw = format!(
            "raw replay https://hail.example/cb?code={URL_CODE}&state=abc \
             Authorization: Digest username=\"alice\", response=\"{DIGEST_RESPONSE}\"\n"
        );
        pump.file.lock().unwrap().backlog.push(raw.as_bytes());
        let file = pump.attach_file(diagnostics.open_log_writer().unwrap());
        drop(file);
        drop(attached);
        let logged = fs::read(diagnostics.log_dir().join(LOG_FILE)).unwrap();
        assert!(contains(&logged, "raw replay"));
        let destination = dir.join("bundle.tar");
        diagnostics
            .export_bundle(&BundleInfo::new("0.1.0"), &destination)
            .await
            .unwrap();
        let bundle = fs::read(&destination).unwrap();
        for secret in [URL_CODE, DIGEST_RESPONSE] {
            assert!(!contains(&logged, secret), "{secret} reached the log file");
            assert!(!contains(&bundle, secret), "{secret} reached the bundle");
        }
        core.shutdown().await.unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
