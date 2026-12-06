use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::sip_trace::SIP_TRACE_SETTING;
use super::{SIP_TRACE_TTL, SipDirection, SipTrace, SipTraceStatus};
use crate::auth::ManualClock;
use crate::events::EventBus;
use crate::plain_settings::PlainSettings;
use crate::store::Store;

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Fixture {
    dir: PathBuf,
    store: Store,
    settings: PlainSettings,
    clock: Arc<ManualClock>,
}

impl Fixture {
    fn new() -> Fixture {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hail-sip-trace-unit-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("unit.db")).unwrap();
        let settings = PlainSettings::new(store.clone(), EventBus::new(16));
        Fixture {
            dir,
            store,
            settings,
            clock: Arc::new(ManualClock::new()),
        }
    }

    fn trace(&self) -> SipTrace {
        SipTrace::new(self.settings.clone(), self.clock.clone())
    }

    async fn stored(&self) -> Option<i64> {
        self.settings.get_int(SIP_TRACE_SETTING).await.unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.store.close_blocking();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn trace_is_off_by_default_and_records_nothing() {
    let fixture = Fixture::new();
    let trace = fixture.trace();

    assert_eq!(trace.load().await.unwrap(), SipTraceStatus::Off);
    assert!(!trace.record(SipDirection::Sent, "OPTIONS sip:a@b SIP/2.0"));
}

#[tokio::test]
async fn trace_expires_exactly_twenty_four_hours_after_it_was_enabled() {
    assert_eq!(SIP_TRACE_TTL, Duration::from_secs(86_400));
    let fixture = Fixture::new();
    let trace = fixture.trace();
    let SipTraceStatus::On {
        enabled_at,
        expires_at,
    } = trace.enable().await.unwrap()
    else {
        panic!("enabling must turn the trace on");
    };
    assert_eq!(
        expires_at.duration_since(enabled_at).unwrap(),
        Duration::from_secs(86_400)
    );

    fixture.clock.advance(Duration::from_secs(86_399));
    assert!(trace.record(SipDirection::Received, "SIP/2.0 200 OK"));
    assert!(matches!(
        fixture.trace().load().await.unwrap(),
        SipTraceStatus::On { .. }
    ));

    fixture.clock.advance(Duration::from_secs(1));
    assert!(!trace.record(SipDirection::Received, "SIP/2.0 200 OK"));
    assert_eq!(trace.status(), SipTraceStatus::Off);
}

#[tokio::test]
async fn enabled_moment_survives_a_restart_and_expiry_is_persisted_on_load() {
    let fixture = Fixture::new();
    fixture.trace().enable().await.unwrap();

    let restarted = fixture.trace();
    assert!(matches!(
        restarted.load().await.unwrap(),
        SipTraceStatus::On { .. }
    ));

    fixture.clock.advance(Duration::from_secs(86_400));
    let after_a_day = fixture.trace();
    assert_eq!(after_a_day.load().await.unwrap(), SipTraceStatus::Off);
    assert_eq!(fixture.stored().await, Some(0));
}

#[tokio::test]
async fn wall_clock_moved_back_turns_the_trace_off() {
    let fixture = Fixture::new();
    let trace = fixture.trace();
    trace.enable().await.unwrap();

    fixture.clock.set_wall_back(Duration::from_secs(60));

    assert!(!trace.is_active());
}

#[tokio::test]
async fn disable_turns_the_trace_off_now_and_after_a_restart() {
    let fixture = Fixture::new();
    let trace = fixture.trace();
    trace.enable().await.unwrap();

    trace.disable().await.unwrap();

    assert!(!trace.is_active());
    assert_eq!(fixture.trace().load().await.unwrap(), SipTraceStatus::Off);
}
