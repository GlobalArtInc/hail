use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_RESPONSE: u64 = 4096;

fn local_target(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, listen.port())
}

async fn fetch_status(target: SocketAddr) -> Result<u16> {
    let mut stream = TcpStream::connect(target)
        .await
        .with_context(|| format!("cannot connect to {target}"))?;
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .context("cannot send the request")?;
    let mut response = Vec::new();
    stream
        .take(MAX_RESPONSE)
        .read_to_end(&mut response)
        .await
        .context("cannot read the response")?;
    let status_line = response
        .split(|byte| *byte == b'\n')
        .next()
        .and_then(|line| std::str::from_utf8(line).ok())
        .unwrap_or_default();
    let mut parts = status_line.split_whitespace();
    match (parts.next(), parts.next().map(str::parse::<u16>)) {
        (Some(version), Some(Ok(status))) if version.starts_with("HTTP/1.") => Ok(status),
        _ => Err(anyhow::anyhow!("response is not HTTP")),
    }
}

pub async fn check(listen: SocketAddr) -> Result<()> {
    let target = local_target(listen);
    let status = tokio::time::timeout(TIMEOUT, fetch_status(target))
        .await
        .map_err(|_| anyhow::anyhow!("no answer from {target} within {}s", TIMEOUT.as_secs()))??;
    if status == 200 {
        Ok(())
    } else {
        Err(anyhow::anyhow!("/healthz on {target} returned {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unspecified_listen_addresses_map_to_loopback() {
        let v6: SocketAddr = "[::]:8080".parse().unwrap();
        assert_eq!(local_target(v6), "[::1]:8080".parse().unwrap());
        let v4: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        assert_eq!(local_target(v4), "127.0.0.1:8080".parse().unwrap());
        let fixed: SocketAddr = "10.0.0.5:8080".parse().unwrap();
        assert_eq!(local_target(fixed), fixed);
    }
}
