use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use hail_core::diagnostics::{LogSink, RedactingMakeWriter, Redactor};
use tracing::{Level, Subscriber};

const QUEUE: usize = 1024;
const CONTROL_WAIT: Duration = Duration::from_secs(5);
const SEND_RETRY: Duration = Duration::from_millis(5);
const FOREIGN_SUBSCRIBER: &str =
    "hail-ffi: another tracing subscriber is installed in this process, so core logs go there";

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

struct Sink {
    items: SyncSender<Item>,
    dropped: Arc<AtomicU64>,
}

impl LogSink for Sink {
    fn write_record(&self, record: &[u8]) -> io::Result<()> {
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
        })
    }

    fn attach(&'static self, writer: Arc<dyn LogWriter>) -> io::Result<Attached> {
        let id = self.active.fetch_add(1, Ordering::AcqRel) + 1;
        let deadline = Instant::now() + self.wait;
        self.send_until(Item::Attach(writer, id), deadline)
            .map_err(|error| match error {
                TrySendError::Full(()) => io::Error::from(io::ErrorKind::TimedOut),
                TrySendError::Disconnected(()) => io::Error::from(io::ErrorKind::BrokenPipe),
            })?;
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
        if !self.pump.detach(self.id) {
            self.pump
                .note("hail-ffi: the log writer did not finish in time and was detached");
        }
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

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
}
