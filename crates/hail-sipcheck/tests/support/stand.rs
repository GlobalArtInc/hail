use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;

use super::certs::Identity;

const TLS_RECORD: u8 = 0x16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Silent,
    OptionsOnly,
    Status { options: u16, register: u16 },
    ForeignCallId,
    Truncated,
    Giant,
}

pub const REGISTRAR: Reply = Reply::Status {
    options: 200,
    register: 401,
};

#[derive(Debug, Clone, Copy)]
pub struct Behaviour {
    pub udp: Reply,
    pub tcp: Reply,
    pub tls: Reply,
    pub delay: Duration,
}

impl Behaviour {
    pub fn every(reply: Reply) -> Behaviour {
        Behaviour {
            udp: reply,
            tcp: reply,
            tls: reply,
            delay: Duration::ZERO,
        }
    }
}

#[derive(Clone, Default)]
pub struct Seen {
    hits: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Seen {
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    fn hit(&self) {
        self.hits.fetch_add(1, Ordering::SeqCst);
    }

    fn record(&self, request: &str) {
        self.requests.lock().unwrap().push(request.to_owned());
    }
}

pub struct Stand {
    pub port: u16,
    pub seen: Seen,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Stand {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn header<'a>(request: &'a str, name: &str) -> &'a str {
    request
        .split("\r\n")
        .find(|line| {
            line.split_once(':')
                .is_some_and(|(found, _)| found.eq_ignore_ascii_case(name))
        })
        .unwrap_or_default()
}

pub fn answer(request: &str, reply: Reply) -> Option<Vec<u8>> {
    let method = request.split(' ').next()?;
    let echoed = format!(
        "{}\r\n{}\r\n{};tag=stand\r\n{}\r\n",
        header(request, "Via"),
        header(request, "From"),
        header(request, "To"),
        header(request, "CSeq"),
    );
    let call_id = header(request, "Call-ID");
    let text = match reply {
        Reply::Silent => return None,
        Reply::OptionsOnly if method == "REGISTER" => return None,
        Reply::OptionsOnly => {
            format!("SIP/2.0 200 Stand\r\n{echoed}{call_id}\r\nContent-Length: 0\r\n\r\n")
        }
        Reply::Status { options, register } => {
            let code = if method == "REGISTER" {
                register
            } else {
                options
            };
            format!("SIP/2.0 {code} Stand\r\n{echoed}{call_id}\r\nContent-Length: 0\r\n\r\n")
        }
        Reply::ForeignCallId => {
            format!("SIP/2.0 200 OK\r\n{echoed}Call-ID: someone-else\r\nContent-Length: 0\r\n\r\n")
        }
        Reply::Truncated => {
            format!("SIP/2.0 200 OK\r\n{echoed}{call_id}\r\nContent-Length: 40\r\n\r\nv=0")
        }
        Reply::Giant => format!(
            "SIP/2.0 200 OK\r\n{echoed}{call_id}\r\nX-Pad: {}\r\nContent-Length: 0\r\n\r\n",
            "a".repeat(9000)
        ),
    };
    Some(text.into_bytes())
}

async fn serve_stream<S>(mut stream: S, reply: Reply, delay: Duration, seen: Seen)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            let request = String::from_utf8_lossy(&buffer[..end + 4]).into_owned();
            buffer.drain(..end + 4);
            seen.record(&request);
            if let Some(bytes) = answer(&request, reply) {
                tokio::time::sleep(delay).await;
                if stream.write_all(&bytes).await.is_err() {
                    return;
                }
                if reply == Reply::Truncated {
                    let _ = stream.shutdown().await;
                    return;
                }
            }
            continue;
        }
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(length) => buffer.extend_from_slice(&chunk[..length]),
        }
    }
}

async fn accept(stream: TcpStream, behaviour: Behaviour, tls: Option<TlsAcceptor>, seen: Seen) {
    let mut first = [0u8; 1];
    let is_tls = matches!(stream.peek(&mut first).await, Ok(1) if first[0] == TLS_RECORD);
    match (is_tls, tls) {
        (true, Some(acceptor)) => {
            if let Ok(stream) = acceptor.accept(stream).await {
                serve_stream(stream, behaviour.tls, behaviour.delay, seen).await;
            }
        }
        (true, None) => {}
        (false, _) => serve_stream(stream, behaviour.tcp, behaviour.delay, seen).await,
    }
}

fn acceptor(identity: &Identity) -> TlsAcceptor {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(identity.chain.clone(), identity.key())
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

async fn bind_pair() -> (TcpListener, UdpSocket) {
    for _ in 0..20 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        if let Ok(socket) = UdpSocket::bind(("127.0.0.1", port)).await {
            return (listener, socket);
        }
    }
    panic!("no port is free for both TCP and UDP");
}

pub async fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

impl Stand {
    pub async fn start(behaviour: Behaviour, identity: Option<&Identity>) -> Stand {
        let (listener, socket) = bind_pair().await;
        let port = listener.local_addr().unwrap().port();
        let seen = Seen::default();
        let tls = identity.map(acceptor);
        let tcp_seen = seen.clone();
        let tcp = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tcp_seen.hit();
                tokio::spawn(accept(stream, behaviour, tls.clone(), tcp_seen.clone()));
            }
        });
        let udp_seen = seen.clone();
        let socket = Arc::new(socket);
        let udp = tokio::spawn(async move {
            let mut buffer = vec![0u8; 65_536];
            while let Ok((length, peer)) = socket.recv_from(&mut buffer).await {
                udp_seen.hit();
                let request = String::from_utf8_lossy(&buffer[..length]).into_owned();
                udp_seen.record(&request);
                let socket = Arc::clone(&socket);
                tokio::spawn(async move {
                    if let Some(bytes) = answer(&request, behaviour.udp) {
                        tokio::time::sleep(behaviour.delay).await;
                        let _ = socket.send_to(&bytes, peer).await;
                    }
                });
            }
        });
        Stand {
            port,
            seen,
            tasks: vec![tcp, udp],
        }
    }

    pub fn address(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }
}
