use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

use crate::config::TrustedProxies;

pub const WINDOW: Duration = Duration::from_secs(60);
pub const DEFAULT_CAPACITY: usize = 10_000;
pub const ANY_CLIENT: &str = "*";
const IPV6_NETWORK_MASK: u128 = !0 << 64;
const FORWARDED_FOR: &str = "x-forwarded-for";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LimitKey {
    network: Option<IpAddr>,
    client: &'static str,
}

impl LimitKey {
    pub fn new(address: Option<IpAddr>, client: &'static str) -> LimitKey {
        LimitKey {
            network: address.map(network),
            client,
        }
    }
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
    windows: Mutex<HashMap<LimitKey, Window>>,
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

fn forwarded_hop(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    entry.parse::<IpAddr>().ok().or_else(|| {
        entry
            .parse::<std::net::SocketAddr>()
            .ok()
            .map(|addr| addr.ip())
    })
}

pub fn client_ip(
    peer: Option<IpAddr>,
    headers: &HeaderMap,
    trusted: &TrustedProxies,
) -> Option<IpAddr> {
    let peer = peer?;
    if !trusted.contains(peer) {
        return Some(peer);
    }
    let hops: Vec<&str> = headers
        .get_all(FORWARDED_FOR)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .collect();
    for hop in hops.iter().rev() {
        match forwarded_hop(hop) {
            Some(address) if trusted.contains(address) => continue,
            Some(address) => return Some(address),
            None => return Some(peer),
        }
    }
    Some(peer)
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

    fn slot<'a>(
        &self,
        windows: &'a mut HashMap<LimitKey, Window>,
        key: LimitKey,
        now: Instant,
    ) -> &'a mut Window {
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
        entry
    }

    fn limited(&self, entry: &Window, now: Instant) -> Decision {
        let remaining = self
            .window
            .saturating_sub(now.duration_since(entry.started));
        Decision::Limit {
            retry_after_secs: whole_seconds_up(remaining),
        }
    }

    pub fn admit(&self, key: LimitKey, now: Instant) -> Decision {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = self.slot(&mut windows, key, now);
        if entry.count >= self.limit {
            return self.limited(entry, now);
        }
        entry.count += 1;
        Decision::Allow
    }

    pub fn check(&self, key: LimitKey, now: Instant) -> Decision {
        let windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        match windows.get(&key) {
            Some(entry)
                if now.duration_since(entry.started) < self.window && entry.count >= self.limit =>
            {
                self.limited(entry, now)
            }
            _ => Decision::Allow,
        }
    }

    pub fn release(&self, key: LimitKey, now: Instant) {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = windows.get_mut(&key)
            && now.duration_since(entry.started) < self.window
        {
            entry.count = entry.count.saturating_sub(1);
        }
    }

    pub fn record(&self, key: LimitKey, now: Instant) {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = self.slot(&mut windows, key, now);
        entry.count = entry.count.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use axum::http::HeaderValue;

    use super::*;
    use crate::config::IpNetwork;

    fn ip(text: &str) -> Option<IpAddr> {
        Some(text.parse().unwrap())
    }

    fn key(text: &str, client: &'static str) -> LimitKey {
        LimitKey::new(ip(text), client)
    }

    #[test]
    fn admitted_requests_count_until_the_window_ends() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60), 100);
        let start = Instant::now();
        let desktop = key("192.0.2.1", "hail-desktop");
        assert_eq!(limiter.admit(desktop, start), Decision::Allow);
        assert_eq!(limiter.admit(desktop, start), Decision::Allow);
        assert_eq!(
            limiter.admit(desktop, start + Duration::from_millis(500)),
            Decision::Limit {
                retry_after_secs: 60
            }
        );
        assert_eq!(
            limiter.admit(key("192.0.2.2", "hail-desktop"), start),
            Decision::Allow
        );
        assert_eq!(
            limiter.admit(key("192.0.2.1", "hail-cli"), start),
            Decision::Allow
        );
        assert_eq!(
            limiter.admit(desktop, start + Duration::from_secs(60)),
            Decision::Allow
        );
    }

    #[test]
    fn checks_do_not_count_and_records_do() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60), 100);
        let now = Instant::now();
        let failing = key("192.0.2.3", "hail-ios");
        for _ in 0..5 {
            assert_eq!(limiter.check(failing, now), Decision::Allow);
        }
        assert_eq!(limiter.tracked(), 0);
        limiter.record(failing, now);
        limiter.record(failing, now);
        assert!(matches!(
            limiter.check(failing, now),
            Decision::Limit { .. }
        ));
    }

    #[test]
    fn released_slots_are_given_back_within_the_window() {
        let limiter = RateLimiter::new(1, Duration::from_secs(60), 100);
        let now = Instant::now();
        let address = key("192.0.2.4", ANY_CLIENT);
        assert_eq!(limiter.admit(address, now), Decision::Allow);
        assert!(matches!(
            limiter.admit(address, now),
            Decision::Limit { .. }
        ));
        limiter.release(address, now);
        assert_eq!(limiter.admit(address, now), Decision::Allow);
        limiter.release(key("192.0.2.5", ANY_CLIENT), now);
        assert_eq!(limiter.tracked(), 1);
    }

    #[test]
    fn ipv6_addresses_share_their_64_bit_network() {
        let limiter = RateLimiter::new(1, Duration::from_secs(60), 100);
        let now = Instant::now();
        assert_eq!(
            limiter.admit(key("2001:db8::1", "hail-ios"), now),
            Decision::Allow
        );
        assert!(matches!(
            limiter.admit(key("2001:db8::ffff:1", "hail-ios"), now),
            Decision::Limit { .. }
        ));
        assert_eq!(
            limiter.admit(key("2001:db8:0:1::1", "hail-ios"), now),
            Decision::Allow
        );
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 0, 2, 9).to_ipv6_mapped());
        assert_eq!(
            limiter.admit(LimitKey::new(Some(mapped), "hail-ios"), now),
            Decision::Allow
        );
        assert!(matches!(
            limiter.admit(key("192.0.2.9", "hail-ios"), now),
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
            assert_eq!(limiter.admit(key(address, "hail-cli"), at), Decision::Allow);
        }
        assert_eq!(limiter.tracked(), 3);
        assert_eq!(
            limiter.admit(
                key("192.0.2.1", "hail-cli"),
                start + Duration::from_millis(10)
            ),
            Decision::Allow
        );
        assert_eq!(limiter.tracked(), 3);
    }

    fn forwarded(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(FORWARDED_FOR, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn forwarded_for_is_trusted_only_from_configured_proxies() {
        let none = TrustedProxies::default();
        let proxies = TrustedProxies::new(vec![
            "10.0.0.0/8".parse::<IpNetwork>().unwrap(),
            "192.0.2.10".parse::<IpNetwork>().unwrap(),
        ]);
        let spoofed = forwarded(&["203.0.113.66"]);
        assert_eq!(
            client_ip(ip("198.51.100.1"), &spoofed, &none),
            ip("198.51.100.1")
        );
        assert_eq!(
            client_ip(ip("198.51.100.1"), &spoofed, &proxies),
            ip("198.51.100.1")
        );
        let chain = forwarded(&["203.0.113.66, 198.51.100.7", "10.1.1.1"]);
        assert_eq!(
            client_ip(ip("192.0.2.10"), &chain, &proxies),
            ip("198.51.100.7")
        );
        assert_eq!(
            client_ip(ip("192.0.2.10"), &forwarded(&[]), &proxies),
            ip("192.0.2.10")
        );
        let broken = forwarded(&["198.51.100.7, garbage"]);
        assert_eq!(
            client_ip(ip("192.0.2.10"), &broken, &proxies),
            ip("192.0.2.10")
        );
        assert_eq!(client_ip(None, &chain, &proxies), None);
    }
}
