use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use rustls::RootCertStore;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::{Instant, timeout_at};

use crate::guard;
use crate::message::{Method, Outgoing, Pair};
use crate::model::{
    Class, Limits, MAX_RESPONSE_BYTES, Outcome, Probe, ProbeTransport, TargetReport, TlsResult,
    TlsVerdict,
};
use crate::resolve::Endpoint;
use crate::response::{self, Frame, Matched};
use crate::support::{earliest, millis};
use crate::tls;

const READ_CHUNK: usize = 2048;

pub(crate) struct Context {
    pub domain: String,
    pub user: String,
    pub allow_private: bool,
    pub allow_self_signed: bool,
    pub pins: Vec<[u8; 32]>,
    pub roots: Arc<RootCertStore>,
    pub limits: Limits,
    pub deadline: Instant,
}

struct Exchange {
    probe: Probe,
    round_trip_ms: Option<u32>,
}

impl Exchange {
    fn failed(outcome: Outcome) -> Exchange {
        Exchange {
            probe: Probe::failed(outcome),
            round_trip_ms: None,
        }
    }
}

pub(crate) fn register_class(status: u16) -> Class {
    match status {
        200..=299 => Class::OpenRegistrar,
        401 | 407 => Class::Challenge,
        403 => Class::Forbidden,
        404 => Class::UnknownUser,
        500..=599 => Class::ServerError,
        _ => Class::Other,
    }
}

pub(crate) fn options_class(status: u16) -> Class {
    match status {
        200..=299 => Class::Alive,
        401 | 407 => Class::Challenge,
        403 => Class::Forbidden,
        500..=599 => Class::ServerError,
        _ => Class::Other,
    }
}

fn answered(sent: &Outgoing, status: u16, started: Instant) -> Exchange {
    let class = match sent.method {
        Method::Options => options_class(status),
        Method::Register => register_class(status),
    };
    Exchange {
        probe: Probe {
            outcome: Outcome::Answered,
            status: Some(status),
            class: Some(class),
        },
        round_trip_ms: Some(millis(started.elapsed())),
    }
}

fn io_outcome(error: &io::Error) -> Outcome {
    match error.kind() {
        io::ErrorKind::ConnectionRefused
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => Outcome::Refused,
        io::ErrorKind::TimedOut => Outcome::Timeout,
        _ => Outcome::Unreachable,
    }
}

fn unspecified(address: IpAddr) -> SocketAddr {
    match address {
        IpAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        IpAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    }
}

async fn udp_exchange(
    socket: &UdpSocket,
    bytes: &[u8],
    sent: &Outgoing,
    earlier: Option<&str>,
    context: &Context,
) -> Exchange {
    let started = Instant::now();
    let until = earliest(context.deadline, context.limits.udp_wait);
    let mut buffer = vec![0u8; MAX_RESPONSE_BYTES + 1];
    let mut sent_at = started;
    let mut retransmits = context.limits.udp_retransmits.iter();
    let mut next = retransmits.next().map(|gap| sent_at + *gap);
    if let Err(error) = socket.send(bytes).await {
        return Exchange::failed(io_outcome(&error));
    }
    loop {
        let wake = next.map_or(until, |at| at.min(until));
        match timeout_at(wake, socket.recv(&mut buffer)).await {
            Ok(Ok(length)) => {
                let Ok(response) = response::datagram(&buffer[..length]) else {
                    return Exchange::failed(Outcome::InvalidResponse);
                };
                match response::matched(&response, sent, earlier) {
                    Matched::Final(status) => return answered(sent, status, started),
                    Matched::Provisional | Matched::Earlier => {}
                    Matched::Foreign => return Exchange::failed(Outcome::InvalidResponse),
                }
            }
            Ok(Err(error)) => return Exchange::failed(io_outcome(&error)),
            Err(_) if Instant::now() >= until => return Exchange::failed(Outcome::Timeout),
            Err(_) => {
                if let Err(error) = socket.send(bytes).await {
                    return Exchange::failed(io_outcome(&error));
                }
                sent_at = Instant::now();
                next = retransmits.next().map(|gap| sent_at + *gap);
            }
        }
    }
}

async fn udp(endpoint: &Endpoint, pair: &Pair, context: &Context) -> (Exchange, Exchange) {
    let target = SocketAddr::new(endpoint.address, endpoint.port);
    let socket = match UdpSocket::bind(unspecified(endpoint.address)).await {
        Ok(socket) => socket,
        Err(error) => {
            let outcome = io_outcome(&error);
            return (Exchange::failed(outcome), Exchange::failed(outcome));
        }
    };
    let local = match socket
        .connect(target)
        .await
        .and_then(|()| socket.local_addr())
    {
        Ok(local) => local,
        Err(error) => {
            let outcome = io_outcome(&error);
            return (Exchange::failed(outcome), Exchange::failed(outcome));
        }
    };
    let transport = ProbeTransport::Udp;
    let options = pair
        .options
        .render(&context.domain, &context.user, transport, local);
    let first = udp_exchange(&socket, &options, &pair.options, None, context).await;
    let register = pair
        .register
        .render(&context.domain, &context.user, transport, local);
    let earlier = Some(pair.options.call_id.as_str());
    let second = udp_exchange(&socket, &register, &pair.register, earlier, context).await;
    (first, second)
}

async fn stream_exchange<S>(
    stream: &mut S,
    sent: &Outgoing,
    bytes: &[u8],
    context: &Context,
) -> Exchange
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let started = Instant::now();
    let until = earliest(context.deadline, context.limits.response);
    match timeout_at(until, stream.write_all(bytes)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Exchange::failed(io_outcome(&error)),
        Err(_) => return Exchange::failed(Outcome::Timeout),
    }
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; READ_CHUNK];
    loop {
        match response::frame(&buffer) {
            Frame::Invalid => return Exchange::failed(Outcome::InvalidResponse),
            Frame::Complete { start, end } => {
                let Ok(parsed) = response::framed(&buffer[start..end]) else {
                    return Exchange::failed(Outcome::InvalidResponse);
                };
                match response::matched(&parsed, sent, None) {
                    Matched::Final(status) => return answered(sent, status, started),
                    Matched::Provisional => {
                        buffer.drain(..end);
                        continue;
                    }
                    Matched::Earlier | Matched::Foreign => {
                        return Exchange::failed(Outcome::InvalidResponse);
                    }
                }
            }
            Frame::Incomplete if buffer.len() > MAX_RESPONSE_BYTES => {
                return Exchange::failed(Outcome::InvalidResponse);
            }
            Frame::Incomplete => {}
        }
        match timeout_at(until, stream.read(&mut chunk)).await {
            Ok(Ok(0)) => return Exchange::failed(Outcome::InvalidResponse),
            Ok(Ok(length)) => buffer.extend_from_slice(&chunk[..length]),
            Ok(Err(error)) => return Exchange::failed(io_outcome(&error)),
            Err(_) => return Exchange::failed(Outcome::Timeout),
        }
    }
}

enum Opened {
    Tcp(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>, TlsResult),
    Failed(Outcome, Option<TlsResult>),
}

fn handshake_failed() -> TlsResult {
    TlsResult {
        verdict: TlsVerdict::HandshakeFailed,
        accepted_by_policy: false,
    }
}

async fn open(endpoint: &Endpoint, context: &Context) -> Opened {
    let target = SocketAddr::new(endpoint.address, endpoint.port);
    let budget = match endpoint.transport {
        ProbeTransport::Tls => context.limits.tls_connect,
        ProbeTransport::Udp | ProbeTransport::Tcp => context.limits.tcp_connect,
    };
    let until = earliest(context.deadline, budget);
    let stream = match timeout_at(until, TcpStream::connect(target)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => return Opened::Failed(io_outcome(&error), None),
        Err(_) => return Opened::Failed(Outcome::Timeout, None),
    };
    if endpoint.transport != ProbeTransport::Tls {
        return Opened::Tcp(stream);
    }
    let Ok(name) = ServerName::try_from(context.domain.clone()) else {
        return Opened::Failed(Outcome::TlsFailed, Some(handshake_failed()));
    };
    let Ok((connector, recording)) = tls::connector(context.roots.clone(), context.pins.clone())
    else {
        return Opened::Failed(Outcome::TlsFailed, Some(handshake_failed()));
    };
    match timeout_at(until, connector.connect(name, stream)).await {
        Ok(Ok(stream)) => {
            let verdict = recording.verdict().unwrap_or(TlsVerdict::HandshakeFailed);
            let result = TlsResult {
                verdict,
                accepted_by_policy: tls::accepted(verdict, context.allow_self_signed),
            };
            Opened::Tls(Box::new(stream), result)
        }
        Ok(Err(_)) => Opened::Failed(Outcome::TlsFailed, Some(handshake_failed())),
        Err(_) => Opened::Failed(Outcome::Timeout, Some(handshake_failed())),
    }
}

enum Attempt {
    NotConnected(Outcome, Option<TlsResult>),
    Connected(Exchange, Option<TlsResult>),
}

async fn stream_request(endpoint: &Endpoint, sent: &Outgoing, context: &Context) -> Attempt {
    let render =
        |local: SocketAddr| sent.render(&context.domain, &context.user, endpoint.transport, local);
    match open(endpoint, context).await {
        Opened::Failed(outcome, tls) => Attempt::NotConnected(outcome, tls),
        Opened::Tcp(mut stream) => match stream.local_addr() {
            Ok(local) => Attempt::Connected(
                stream_exchange(&mut stream, sent, &render(local), context).await,
                None,
            ),
            Err(error) => Attempt::NotConnected(io_outcome(&error), None),
        },
        Opened::Tls(mut stream, result) => match stream.get_ref().0.local_addr() {
            Ok(local) => Attempt::Connected(
                stream_exchange(&mut stream, sent, &render(local), context).await,
                Some(result),
            ),
            Err(error) => Attempt::NotConnected(io_outcome(&error), Some(result)),
        },
    }
}

async fn stream(
    endpoint: &Endpoint,
    pair: &Pair,
    context: &Context,
) -> (Exchange, Exchange, Option<TlsResult>) {
    match stream_request(endpoint, &pair.options, context).await {
        Attempt::NotConnected(outcome, tls) => {
            (Exchange::failed(outcome), Exchange::failed(outcome), tls)
        }
        Attempt::Connected(first, tls) => {
            let second = match stream_request(endpoint, &pair.register, context).await {
                Attempt::NotConnected(outcome, _) => Exchange::failed(outcome),
                Attempt::Connected(second, _) => second,
            };
            (first, second, tls)
        }
    }
}

pub(crate) fn blocked(endpoint: &Endpoint, context: &Context) -> bool {
    !context.allow_private && guard::is_forbidden(endpoint.address)
}

pub(crate) fn report(
    endpoint: &Endpoint,
    options: Probe,
    register: Probe,
    tls: Option<TlsResult>,
    round_trip_ms: Option<u32>,
) -> TargetReport {
    TargetReport {
        transport: endpoint.transport,
        host: endpoint.host.clone(),
        address: endpoint.address,
        port: endpoint.port,
        options,
        register,
        tls,
        round_trip_ms,
    }
}

pub(crate) async fn probe(endpoint: &Endpoint, pair: &Pair, context: &Context) -> TargetReport {
    let (first, second, tls) = match endpoint.transport {
        ProbeTransport::Udp => {
            let (first, second) = udp(endpoint, pair, context).await;
            (first, second, None)
        }
        ProbeTransport::Tcp | ProbeTransport::Tls => stream(endpoint, pair, context).await,
    };
    let round_trip_ms = first.round_trip_ms.or(second.round_trip_ms);
    report(endpoint, first.probe, second.probe, tls, round_trip_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_fall_into_their_classes() {
        for (status, register, options) in [
            (200, Class::OpenRegistrar, Class::Alive),
            (202, Class::OpenRegistrar, Class::Alive),
            (302, Class::Other, Class::Other),
            (401, Class::Challenge, Class::Challenge),
            (407, Class::Challenge, Class::Challenge),
            (403, Class::Forbidden, Class::Forbidden),
            (404, Class::UnknownUser, Class::Other),
            (480, Class::Other, Class::Other),
            (500, Class::ServerError, Class::ServerError),
            (503, Class::ServerError, Class::ServerError),
            (599, Class::ServerError, Class::ServerError),
            (600, Class::Other, Class::Other),
        ] {
            assert_eq!(register_class(status), register, "REGISTER {status}");
            assert_eq!(options_class(status), options, "OPTIONS {status}");
        }
    }
}
