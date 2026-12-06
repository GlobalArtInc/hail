use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::Mutex;

use crate::auth::Clock;
use crate::error::CoreError;
use crate::plain_settings::PlainSettings;

pub const SIP_TRACE_TTL: Duration = Duration::from_secs(TTL_SECONDS.unsigned_abs());
pub const SIP_TRACE_TARGET: &str = "hail::sip_trace";
pub(crate) const SIP_TRACE_SETTING: &str = "diagnostics.sip_trace_enabled_at";
const OFF: i64 = 0;
const TTL_SECONDS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SipTraceStatus {
    Off,
    On {
        enabled_at: SystemTime,
        expires_at: SystemTime,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SipDirection {
    Sent,
    Received,
}

impl SipDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            SipDirection::Sent => "sent",
            SipDirection::Received => "received",
        }
    }
}

struct Inner {
    settings: PlainSettings,
    clock: Arc<dyn Clock>,
    enabled_at: AtomicI64,
    changes: Mutex<()>,
}

#[derive(Clone)]
pub struct SipTrace {
    inner: Arc<Inner>,
}

fn is_active(enabled_at: i64, now: i64) -> bool {
    enabled_at > OFF
        && now
            .checked_sub(enabled_at)
            .is_some_and(|elapsed| (0..TTL_SECONDS).contains(&elapsed))
}

fn at_seconds(seconds: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds.unsigned_abs())
}

impl SipTrace {
    pub(crate) fn new(settings: PlainSettings, clock: Arc<dyn Clock>) -> SipTrace {
        SipTrace {
            inner: Arc::new(Inner {
                settings,
                clock,
                enabled_at: AtomicI64::new(OFF),
                changes: Mutex::new(()),
            }),
        }
    }

    fn now(&self) -> Option<i64> {
        let since = self.inner.clock.wall().duration_since(UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    }

    pub async fn load(&self) -> Result<SipTraceStatus, CoreError> {
        let _guard = self.inner.changes.lock().await;
        let stored = match self.inner.settings.get_int(SIP_TRACE_SETTING).await {
            Ok(stored) => stored.unwrap_or(OFF),
            Err(CoreError::SettingTypeMismatch { .. } | CoreError::CorruptSetting { .. }) => {
                i64::MIN
            }
            Err(error) => {
                self.inner.enabled_at.store(OFF, Ordering::Release);
                return Err(error);
            }
        };
        let active = self.now().is_some_and(|now| is_active(stored, now));
        if active {
            self.inner.enabled_at.store(stored, Ordering::Release);
        } else {
            self.inner.enabled_at.store(OFF, Ordering::Release);
            if stored != OFF {
                self.inner.settings.set(SIP_TRACE_SETTING, OFF).await?;
            }
        }
        Ok(self.status())
    }

    pub async fn enable(&self) -> Result<SipTraceStatus, CoreError> {
        let _guard = self.inner.changes.lock().await;
        let now = self.now().ok_or(CoreError::ClockBeforeEpoch)?;
        let previous = self.inner.enabled_at.swap(now, Ordering::AcqRel);
        if let Err(error) = self.inner.settings.set(SIP_TRACE_SETTING, now).await {
            self.inner.enabled_at.store(previous, Ordering::Release);
            return Err(error);
        }
        Ok(self.status())
    }

    pub async fn disable(&self) -> Result<(), CoreError> {
        let _guard = self.inner.changes.lock().await;
        self.inner.enabled_at.store(OFF, Ordering::Release);
        self.inner.settings.set(SIP_TRACE_SETTING, OFF).await
    }

    pub fn status(&self) -> SipTraceStatus {
        loop {
            let enabled_at = self.inner.enabled_at.load(Ordering::Acquire);
            if enabled_at == OFF {
                return SipTraceStatus::Off;
            }
            if self.now().is_some_and(|now| is_active(enabled_at, now)) {
                return SipTraceStatus::On {
                    enabled_at: at_seconds(enabled_at),
                    expires_at: at_seconds(enabled_at) + SIP_TRACE_TTL,
                };
            }
            let expired = self.inner.enabled_at.compare_exchange(
                enabled_at,
                OFF,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            if expired.is_ok() {
                return SipTraceStatus::Off;
            }
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.status(), SipTraceStatus::On { .. })
    }

    pub fn record(&self, direction: SipDirection, message: &str) -> bool {
        if !self.is_active() {
            return false;
        }
        tracing::info!(
            target: SIP_TRACE_TARGET,
            direction = direction.as_str(),
            "{message}"
        );
        true
    }
}
