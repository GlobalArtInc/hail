use std::net::IpAddr;

use time::{Duration, OffsetDateTime};

pub const DEFAULT_THRESHOLD: u32 = 10;
pub const DEFAULT_NAME_THRESHOLD: u32 = 100;
pub const DEFAULT_BASE: Duration = Duration::minutes(1);
pub const DEFAULT_MAX: Duration = Duration::minutes(15);
pub const DEFAULT_WINDOW: Duration = Duration::minutes(15);
pub const DEFAULT_KNOWN_NETWORK_TTL: Duration = Duration::days(90);
pub const DEFAULT_KNOWN_NETWORKS_PER_USER: u32 = 20;
const MAX_DOUBLINGS: i32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockoutPolicy {
    pub threshold: u32,
    pub name_threshold: u32,
    pub base: Duration,
    pub max: Duration,
    pub window: Duration,
    pub known_network_ttl: Duration,
    pub known_networks_per_user: u32,
}

impl Default for LockoutPolicy {
    fn default() -> LockoutPolicy {
        LockoutPolicy {
            threshold: DEFAULT_THRESHOLD,
            name_threshold: DEFAULT_NAME_THRESHOLD,
            base: DEFAULT_BASE,
            max: DEFAULT_MAX,
            window: DEFAULT_WINDOW,
            known_network_ttl: DEFAULT_KNOWN_NETWORK_TTL,
            known_networks_per_user: DEFAULT_KNOWN_NETWORKS_PER_USER,
        }
    }
}

fn bounded(threshold: u32) -> i32 {
    i32::try_from(threshold).unwrap_or(i32::MAX).max(1)
}

impl LockoutPolicy {
    pub fn local_threshold(&self) -> i32 {
        bounded(self.threshold)
    }

    pub fn name_threshold(&self) -> i32 {
        bounded(self.name_threshold)
    }

    pub fn lock_for(&self, failures: i32) -> Duration {
        let doublings = failures
            .saturating_sub(self.local_threshold())
            .clamp(0, MAX_DOUBLINGS);
        let factor = 1_i64 << doublings;
        let seconds = self.base.whole_seconds().saturating_mul(factor);
        Duration::seconds(seconds).min(self.max)
    }

    pub fn stale_before(&self, now: OffsetDateTime) -> OffsetDateTime {
        now - self.window
    }

    pub fn known_since(&self, now: OffsetDateTime) -> OffsetDateTime {
        now - self.known_network_ttl
    }

    pub fn kept_networks(&self) -> i64 {
        i64::from(self.known_networks_per_user.max(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetworkGroup {
    V4([u8; 3]),
    V6([u8; 8]),
    Unknown,
}

impl NetworkGroup {
    pub fn of(address: Option<IpAddr>) -> NetworkGroup {
        let Some(address) = address else {
            return NetworkGroup::Unknown;
        };
        let canonical = match address {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
            v4 => v4,
        };
        match canonical {
            IpAddr::V4(v4) => {
                let [a, b, c, _] = v4.octets();
                NetworkGroup::V4([a, b, c])
            }
            IpAddr::V6(v6) => {
                let mut prefix = [0_u8; 8];
                prefix.copy_from_slice(&v6.octets()[..8]);
                NetworkGroup::V6(prefix)
            }
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        match self {
            NetworkGroup::V4(prefix) => [&[4_u8][..], prefix].concat(),
            NetworkGroup::V6(prefix) => [&[6_u8][..], prefix].concat(),
            NetworkGroup::Unknown => vec![0],
        }
    }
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

    fn group(text: &str) -> NetworkGroup {
        NetworkGroup::of(Some(text.parse().unwrap()))
    }

    #[test]
    fn addresses_group_by_ipv4_24_and_ipv6_64_networks() {
        assert_eq!(group("198.51.100.7"), group("198.51.100.250"));
        assert_ne!(group("198.51.100.7"), group("198.51.101.7"));
        assert_eq!(group("2001:db8:0:1::1"), group("2001:db8:0:1:ffff::9"));
        assert_ne!(group("2001:db8:0:1::1"), group("2001:db8:0:2::1"));
        assert_eq!(group("::ffff:198.51.100.7"), group("198.51.100.9"));
        assert_eq!(NetworkGroup::of(None), NetworkGroup::Unknown);
        assert_ne!(group("0.0.0.1").encode(), NetworkGroup::Unknown.encode());
    }
}
