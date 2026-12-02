use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

use crate::store::OrgScope;
use crate::store::refresh_families::TokenHash;
use crate::store::signin_failures::FailureWindow;

const KEY_CONTEXT: &[u8] = b"hail-signin-failure\0";
const MAX_DOUBLINGS: i32 = 30;

pub const DEFAULT_THRESHOLD: u32 = 10;
pub const DEFAULT_BASE: Duration = Duration::minutes(1);
pub const DEFAULT_MAX: Duration = Duration::minutes(15);
pub const DEFAULT_WINDOW: Duration = Duration::minutes(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockoutPolicy {
    pub threshold: u32,
    pub base: Duration,
    pub max: Duration,
    pub window: Duration,
}

impl Default for LockoutPolicy {
    fn default() -> LockoutPolicy {
        LockoutPolicy {
            threshold: DEFAULT_THRESHOLD,
            base: DEFAULT_BASE,
            max: DEFAULT_MAX,
            window: DEFAULT_WINDOW,
        }
    }
}

impl LockoutPolicy {
    fn threshold(&self) -> i32 {
        i32::try_from(self.threshold).unwrap_or(i32::MAX).max(1)
    }

    pub fn lock_for(&self, failures: i32) -> Duration {
        let doublings = failures
            .saturating_sub(self.threshold())
            .clamp(0, MAX_DOUBLINGS);
        let factor = 1_i64 << doublings;
        let seconds = self.base.whole_seconds().saturating_mul(factor);
        Duration::seconds(seconds).min(self.max)
    }

    pub fn window(&self, now: OffsetDateTime) -> FailureWindow {
        FailureWindow {
            stale_before: now - self.window,
            threshold: self.threshold(),
        }
    }
}

pub fn failure_key(scope: &OrgScope, normalized_username: &str) -> TokenHash {
    let mut digest = Sha256::new();
    digest.update(KEY_CONTEXT);
    digest.update(scope.org_id().as_bytes());
    digest.update(normalized_username.as_bytes());
    let mut key = [0_u8; 32];
    key.copy_from_slice(digest.finalize().as_slice());
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_double_from_the_threshold_up_to_the_maximum() {
        let policy = LockoutPolicy::default();
        let minutes: Vec<i64> = (9..=16)
            .map(|failures| policy.lock_for(failures).whole_minutes())
            .collect();
        assert_eq!(minutes, vec![1, 1, 2, 4, 8, 15, 15, 15]);
        assert_eq!(policy.lock_for(i32::MAX), Duration::minutes(15));
    }
}
