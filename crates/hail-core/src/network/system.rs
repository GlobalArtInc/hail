use std::io;
use std::net::{IpAddr, UdpSocket};

use super::{NetworkState, NetworkWatch};

const ROUTE_PROBES: [(&str, &str); 2] =
    [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9")];

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemNetwork;

impl NetworkWatch for SystemNetwork {
    fn current(&self) -> io::Result<NetworkState> {
        Ok(NetworkState::new(interfaces::addresses()?, route_sources()))
    }
}

fn route_sources() -> Vec<IpAddr> {
    ROUTE_PROBES
        .iter()
        .filter_map(|(local, probe)| {
            let socket = UdpSocket::bind(local).ok()?;
            socket.connect(probe).ok()?;
            socket.local_addr().ok().map(|address| address.ip())
        })
        .collect()
}

#[cfg(unix)]
mod interfaces {
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::ptr;

    struct List(*mut libc::ifaddrs);

    impl Drop for List {
        fn drop(&mut self) {
            unsafe { libc::freeifaddrs(self.0) };
        }
    }

    pub(super) fn addresses() -> io::Result<Vec<IpAddr>> {
        let mut head = ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut head) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let list = List(head);
        let wanted = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_uint;
        let mut found = Vec::new();
        let mut cursor = list.0;
        while let Some(entry) = unsafe { cursor.as_ref() } {
            cursor = entry.ifa_next;
            if entry.ifa_flags & wanted != wanted || entry.ifa_addr.is_null() {
                continue;
            }
            let family = libc::c_int::from(unsafe { (*entry.ifa_addr).sa_family });
            match family {
                libc::AF_INET => {
                    let address =
                        unsafe { ptr::read_unaligned(entry.ifa_addr.cast::<libc::sockaddr_in>()) };
                    found.push(IpAddr::V4(Ipv4Addr::from(u32::from_be(
                        address.sin_addr.s_addr,
                    ))));
                }
                libc::AF_INET6 => {
                    let address =
                        unsafe { ptr::read_unaligned(entry.ifa_addr.cast::<libc::sockaddr_in6>()) };
                    found.push(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.s6_addr)));
                }
                _ => {}
            }
        }
        Ok(found)
    }
}

#[cfg(not(unix))]
mod interfaces {
    use std::io;
    use std::net::IpAddr;

    pub(super) fn addresses() -> io::Result<Vec<IpAddr>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "network interfaces cannot be listed on this platform",
        ))
    }
}
