use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::detector::{Detector, Step};
use super::{NetworkChanges, NetworkState, NetworkWatch, SystemNetwork, WatchSettings};
use crate::provisioning::TokioTimer;

const DEBOUNCE: Duration = Duration::from_secs(1);

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn state(addresses: &[&str]) -> NetworkState {
    NetworkState::new(addresses.iter().map(|text| ip(text)), [])
}

#[test]
fn reordered_addresses_and_link_local_or_loopback_churn_are_not_a_change() {
    let start = Instant::now();
    let mut detector = Detector::new(DEBOUNCE);
    assert_eq!(
        detector.observe(state(&["10.0.0.5", "2001:db8::5"]), start),
        Step::Quiet
    );
    let noisy = state(&[
        "2001:db8::5",
        "fe80::1",
        "127.0.0.1",
        "169.254.3.4",
        "10.0.0.5",
    ]);
    assert_eq!(detector.observe(noisy, start), Step::Quiet);
}

#[test]
fn a_new_ipv6_privacy_address_in_the_same_prefix_is_not_a_change() {
    let start = Instant::now();
    let mut detector = Detector::new(DEBOUNCE);
    let routes = |text: &str| NetworkState::new([ip(text), ip("10.0.0.5")], [ip(text)]);
    detector.observe(routes("2001:db8:1:2:a1b2:c3d4:e5f6:1"), start);
    let rotated = routes("2001:db8:1:2:9999:8888:7777:2");
    assert_eq!(detector.observe(rotated, start), Step::Quiet);
    let moved = routes("2001:db8:1:3:a1b2:c3d4:e5f6:1");
    assert_eq!(
        detector.observe(moved.clone(), start),
        Step::Settle(start + DEBOUNCE)
    );
    assert_eq!(detector.observe(moved, start + DEBOUNCE), Step::Changed);
}

#[test]
fn ipv4_addresses_are_compared_whole() {
    let start = Instant::now();
    let mut detector = Detector::new(DEBOUNCE);
    detector.observe(state(&["10.0.0.5"]), start);
    assert_eq!(
        detector.observe(state(&["10.0.0.6"]), start),
        Step::Settle(start + DEBOUNCE)
    );
}

#[test]
fn a_new_address_set_is_reported_once_after_the_debounce() {
    let start = Instant::now();
    let mut detector = Detector::new(DEBOUNCE);
    detector.observe(state(&["10.0.0.5"]), start);
    let moved = state(&["192.168.1.20"]);
    assert_eq!(
        detector.observe(moved.clone(), start),
        Step::Settle(start + DEBOUNCE)
    );
    let half = start + DEBOUNCE / 2;
    assert_eq!(
        detector.observe(moved.clone(), half),
        Step::Settle(start + DEBOUNCE)
    );
    assert_eq!(
        detector.observe(moved.clone(), start + DEBOUNCE),
        Step::Changed
    );
    assert_eq!(detector.observe(moved, start + DEBOUNCE * 2), Step::Quiet);
}

#[test]
fn a_flap_back_within_the_debounce_is_not_a_change() {
    let start = Instant::now();
    let mut detector = Detector::new(DEBOUNCE);
    detector.observe(state(&["10.0.0.5"]), start);
    detector.observe(state(&[]), start);
    assert_eq!(
        detector.observe(state(&["10.0.0.5"]), start + DEBOUNCE / 2),
        Step::Quiet
    );
    assert_eq!(
        detector.observe(state(&["10.0.0.5"]), start + DEBOUNCE * 2),
        Step::Quiet
    );
}

#[test]
fn a_new_default_route_source_is_a_change() {
    let start = Instant::now();
    let mut detector = Detector::new(DEBOUNCE);
    let addresses = [ip("10.0.0.5"), ip("10.8.0.2")];
    detector.observe(NetworkState::new(addresses, [ip("10.0.0.5")]), start);
    let routed = NetworkState::new(addresses, [ip("10.8.0.2")]);
    detector.observe(routed.clone(), start);
    assert_eq!(detector.observe(routed, start + DEBOUNCE), Step::Changed);
}

#[test]
fn the_system_watch_lists_the_host_addresses() {
    let current = SystemNetwork.current().unwrap();
    assert_eq!(current, SystemNetwork.current().unwrap());
}

struct FakeWatch(Mutex<io::Result<NetworkState>>);

impl FakeWatch {
    fn set(&self, next: io::Result<NetworkState>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = next;
    }
}

impl NetworkWatch for FakeWatch {
    fn current(&self) -> io::Result<NetworkState> {
        match &*self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            Ok(state) => Ok(state.clone()),
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        }
    }
}

async fn changed_within(changes: &mut NetworkChanges, wait: Duration) -> bool {
    tokio::time::timeout(wait, changes.changed()).await.is_ok()
}

#[tokio::test]
async fn the_monitor_reports_one_change_per_settled_address_set() {
    let watch = Arc::new(FakeWatch(Mutex::new(Ok(state(&["10.0.0.5", "10.0.0.6"])))));
    let settings = WatchSettings {
        poll: Duration::from_millis(10),
        debounce: Duration::from_millis(40),
    };
    let mut changes = NetworkChanges::start(
        watch.clone(),
        Arc::new(TokioTimer),
        settings,
        &tokio::runtime::Handle::current(),
    )
    .unwrap();
    let quiet = Duration::from_millis(200);
    assert!(!changed_within(&mut changes, quiet).await);
    watch.set(Ok(state(&["10.0.0.6", "10.0.0.5"])));
    assert!(!changed_within(&mut changes, quiet).await);
    watch.set(Err(io::Error::other("interfaces unavailable")));
    assert!(!changed_within(&mut changes, quiet).await);
    watch.set(Ok(state(&["192.168.1.20"])));
    assert!(changed_within(&mut changes, Duration::from_secs(5)).await);
    assert!(!changed_within(&mut changes, quiet).await);
}

#[test]
fn a_zero_poll_interval_is_refused() {
    let settings = WatchSettings {
        poll: Duration::ZERO,
        debounce: Duration::ZERO,
    };
    assert!(settings.validate().is_err());
    assert!(WatchSettings::default().validate().is_ok());
}
