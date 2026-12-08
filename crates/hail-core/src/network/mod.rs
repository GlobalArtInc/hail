mod detector;
mod monitor;
mod system;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, Ipv6Addr};
use std::time::Duration;

use thiserror::Error;

pub use monitor::NetworkChanges;
pub use system::SystemNetwork;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkState {
    addresses: BTreeSet<IpAddr>,
    routes: BTreeSet<IpAddr>,
}

impl NetworkState {
    pub fn new(
        addresses: impl IntoIterator<Item = IpAddr>,
        routes: impl IntoIterator<Item = IpAddr>,
    ) -> NetworkState {
        NetworkState {
            addresses: addresses.into_iter().filter(usable).map(network).collect(),
            routes: routes.into_iter().filter(usable).map(network).collect(),
        }
    }
}

fn network(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(v6) => {
            let mut segments = v6.segments();
            segments[4..].fill(0);
            IpAddr::V6(Ipv6Addr::from(segments))
        }
    }
}

fn usable(address: &IpAddr) -> bool {
    if address.is_loopback() || address.is_unspecified() || address.is_multicast() {
        return false;
    }
    match address {
        IpAddr::V4(address) => !address.is_link_local(),
        IpAddr::V6(address) => !address.is_unicast_link_local(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("invalid network watch settings: {0}")]
pub struct InvalidWatchSettings(pub &'static str);

pub trait NetworkWatch: Send + Sync + 'static {
    fn current(&self) -> io::Result<NetworkState>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchSettings {
    pub poll: Duration,
    pub debounce: Duration,
}

impl WatchSettings {
    pub const DEFAULT_POLL: Duration = Duration::from_secs(3);
    pub const DEFAULT_DEBOUNCE: Duration = Duration::from_secs(1);
}

impl WatchSettings {
    pub fn validate(&self) -> Result<(), InvalidWatchSettings> {
        if self.poll.is_zero() {
            return Err(InvalidWatchSettings("the poll interval must be positive"));
        }
        Ok(())
    }
}

impl Default for WatchSettings {
    fn default() -> WatchSettings {
        WatchSettings {
            poll: Self::DEFAULT_POLL,
            debounce: Self::DEFAULT_DEBOUNCE,
        }
    }
}
