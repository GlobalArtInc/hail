use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const WINDOW: Duration = Duration::from_secs(60);
pub const DEFAULT_CAPACITY: usize = 10_000;
const IPV6_NETWORK_MASK: u128 = !0 << 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    network: Option<IpAddr>,
    client: &'static str,
}

#[derive(Debug, Clone, Copy)]
struct Window {
    started: Instant,
    count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Limit { retry_after_secs: u64 },
}

#[derive(Debug)]
pub struct RateLimiter {
    limit: u32,
    window: Duration,
    capacity: usize,
    windows: Mutex<HashMap<Key, Window>>,
}

fn network(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & IPV6_NETWORK_MASK)),
        },
    }
}

fn whole_seconds_up(duration: Duration) -> u64 {
    let seconds = duration.as_secs();
    if duration.subsec_nanos() > 0 {
        seconds + 1
    } else {
        seconds.max(1)
    }
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration, capacity: usize) -> RateLimiter {
        RateLimiter {
            limit: limit.max(1),
            window,
            capacity: capacity.max(1),
            windows: Mutex::new(HashMap::new()),
        }
    }

    pub fn per_minute(limit: u32) -> RateLimiter {
        RateLimiter::new(limit, WINDOW, DEFAULT_CAPACITY)
    }

    pub fn tracked(&self) -> usize {
        self.windows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub fn check(&self, peer: Option<IpAddr>, client: &'static str, now: Instant) -> Decision {
        let key = Key {
            network: peer.map(network),
            client,
        };
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if !windows.contains_key(&key) && windows.len() >= self.capacity {
            let window = self.window;
            windows.retain(|_, entry| now.duration_since(entry.started) < window);
            if windows.len() >= self.capacity
                && let Some(oldest) = windows
                    .iter()
                    .min_by_key(|(_, entry)| entry.started)
                    .map(|(key, _)| *key)
            {
                windows.remove(&oldest);
            }
        }
        let entry = windows.entry(key).or_insert(Window {
            started: now,
            count: 0,
        });
        if now.duration_since(entry.started) >= self.window {
            *entry = Window {
                started: now,
                count: 0,
            };
        }
        if entry.count >= self.limit {
            let remaining = self
                .window
                .saturating_sub(now.duration_since(entry.started));
            return Decision::Limit {
                retry_after_secs: whole_seconds_up(remaining),
            };
        }
        entry.count += 1;
        Decision::Allow
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    fn ip(text: &str) -> Option<IpAddr> {
        Some(text.parse().unwrap())
    }

    #[test]
    fn the_limit_applies_per_address_and_client_until_the_window_ends() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60), 100);
        let start = Instant::now();
        assert_eq!(
            limiter.check(ip("192.0.2.1"), "hail-desktop", start),
            Decision::Allow
        );
        assert_eq!(
            limiter.check(ip("192.0.2.1"), "hail-desktop", start),
            Decision::Allow
        );
        assert_eq!(
            limiter.check(
                ip("192.0.2.1"),
                "hail-desktop",
                start + Duration::from_millis(500)
            ),
            Decision::Limit {
                retry_after_secs: 60
            }
        );
        assert_eq!(
            limiter.check(ip("192.0.2.2"), "hail-desktop", start),
            Decision::Allow
        );
        assert_eq!(
            limiter.check(ip("192.0.2.1"), "hail-cli", start),
            Decision::Allow
        );
        assert_eq!(
            limiter.check(
                ip("192.0.2.1"),
                "hail-desktop",
                start + Duration::from_secs(60)
            ),
            Decision::Allow
        );
    }

    #[test]
    fn ipv6_addresses_share_their_64_bit_network() {
        let limiter = RateLimiter::new(1, Duration::from_secs(60), 100);
        let now = Instant::now();
        assert_eq!(
            limiter.check(ip("2001:db8::1"), "hail-ios", now),
            Decision::Allow
        );
        assert!(matches!(
            limiter.check(ip("2001:db8::ffff:1"), "hail-ios", now),
            Decision::Limit { .. }
        ));
        assert_eq!(
            limiter.check(ip("2001:db8:0:1::1"), "hail-ios", now),
            Decision::Allow
        );
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 0, 2, 9).to_ipv6_mapped());
        assert_eq!(
            limiter.check(Some(mapped), "hail-ios", now),
            Decision::Allow
        );
        assert!(matches!(
            limiter.check(ip("192.0.2.9"), "hail-ios", now),
            Decision::Limit { .. }
        ));
    }

    #[test]
    fn memory_stays_bounded_by_evicting_the_oldest_window() {
        let limiter = RateLimiter::new(1, Duration::from_secs(60), 3);
        let start = Instant::now();
        for (offset, address) in ["192.0.2.1", "192.0.2.2", "192.0.2.3", "192.0.2.4"]
            .iter()
            .enumerate()
        {
            let at = start + Duration::from_millis(offset as u64);
            assert_eq!(limiter.check(ip(address), "hail-cli", at), Decision::Allow);
        }
        assert_eq!(limiter.tracked(), 3);
        assert_eq!(
            limiter.check(
                ip("192.0.2.1"),
                "hail-cli",
                start + Duration::from_millis(10)
            ),
            Decision::Allow
        );
        assert_eq!(limiter.tracked(), 3);
    }
}
