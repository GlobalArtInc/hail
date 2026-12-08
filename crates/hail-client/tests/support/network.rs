use std::io;
use std::net::IpAddr;
use std::sync::Mutex;

use hail_core::network::{NetworkState, NetworkWatch};

#[derive(Default)]
pub struct FakeNetwork {
    addresses: Mutex<Vec<IpAddr>>,
}

impl FakeNetwork {
    pub fn set(&self, addresses: &[&str]) {
        *self.addresses.lock().unwrap() =
            addresses.iter().map(|text| text.parse().unwrap()).collect();
    }
}

impl NetworkWatch for FakeNetwork {
    fn current(&self) -> io::Result<NetworkState> {
        Ok(NetworkState::new(
            self.addresses.lock().unwrap().clone(),
            [],
        ))
    }
}
