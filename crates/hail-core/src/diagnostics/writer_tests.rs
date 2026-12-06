use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::Level;
use tracing_subscriber::fmt;

use super::writer::{LOG_FILE, LogFile, LogSink, MAX_RECORD_BYTES, ROTATED_LOG_FILE};
use super::{NumberPolicy, RedactingMakeWriter, Redactor};

const AUTH: &str = "Digest username=\"alice\", response=\"6629fae49393a05397450978507c4ef1\"";
const SDES: &str = "inline:QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVoxMjM0";

#[derive(Default)]
struct MemorySink {
    records: Mutex<Vec<Vec<u8>>>,
}

impl MemorySink {
    fn joined(&self) -> String {
        let records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8(records.concat()).unwrap()
    }
}

impl LogSink for MemorySink {
    fn write_record(&self, record: &[u8]) -> io::Result<()> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record.to_vec());
        Ok(())
    }
}

fn writer(sink: &Arc<MemorySink>) -> RedactingMakeWriter {
    RedactingMakeWriter::new(
        Arc::new(Redactor::new(NumberPolicy::Keep)),
        Arc::clone(sink) as Arc<dyn LogSink>,
    )
}

fn sip_message() -> String {
    format!(
        "REGISTER sip:pbx SIP/2.0\r\nAuthorization: {AUTH}\r\n\r\na=crypto:1 AES_CM_128_HMAC_SHA1_80 {SDES}\r\n"
    )
}

#[test]
fn trace_level_events_are_redacted_in_plain_json_and_coloured_output() {
    let plain = Arc::new(MemorySink::default());
    let json = Arc::new(MemorySink::default());
    let coloured = Arc::new(MemorySink::default());
    tracing::subscriber::with_default(
        fmt()
            .with_max_level(Level::TRACE)
            .with_ansi(false)
            .with_writer(writer(&plain))
            .finish(),
        || tracing::trace!(message = %sip_message(), url = "https://h/cb?code=XyZ123secret"),
    );
    tracing::subscriber::with_default(
        fmt()
            .json()
            .with_max_level(Level::TRACE)
            .with_writer(writer(&json))
            .finish(),
        || tracing::trace!(sip = ?sip_message(), url = "https://h/cb?code=XyZ123secret"),
    );
    tracing::subscriber::with_default(
        fmt()
            .with_max_level(Level::TRACE)
            .with_ansi(true)
            .with_writer(writer(&coloured))
            .finish(),
        || tracing::trace!(authorization = AUTH, url = "https://h/cb?code=XyZ123secret"),
    );

    for sink in [plain, json, coloured] {
        let logged = sink.joined();
        assert!(logged.contains("TRACE"), "{logged:?}");
        for secret in ["6629fae49393a05397450978507c4ef1", SDES, "XyZ123secret"] {
            assert!(
                !logged.contains(secret),
                "{secret:?} leaked into {logged:?}"
            );
        }
    }
}

#[test]
fn oversized_record_is_replaced_by_a_notice() {
    let sink = Arc::new(MemorySink::default());
    let filler = "x".repeat(MAX_RECORD_BYTES);
    tracing::subscriber::with_default(fmt().with_writer(writer(&sink)).finish(), || {
        tracing::info!("{filler} password=hunter2")
    });

    let logged = sink.joined();

    assert!(logged.starts_with("[RECORD DROPPED"));
    assert!(!logged.contains("hunter2"));
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

#[test]
fn log_file_rotates_whole_records_once_the_limit_is_reached() {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "hail-log-file-unit-{}-{unique}",
        std::process::id()
    ));
    let file = LogFile::with_limit(&dir, 16).unwrap();

    file.write_record(b"first record\n").unwrap();
    file.write_record(b"second record\n").unwrap();

    let current = std::fs::read_to_string(dir.join(LOG_FILE)).unwrap();
    let rotated = std::fs::read_to_string(dir.join(ROTATED_LOG_FILE)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(rotated, "first record\n");
    assert_eq!(current, "second record\n");
}
