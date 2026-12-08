use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::auth::client::Transport;
use crate::auth::error::{AuthError, TransportKind};
use crate::auth::http::Http;

const REPLY: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}";
const SHORT_TIMEOUT: Duration = Duration::from_millis(400);
const GUARD: Duration = Duration::from_secs(5);

fn client_info() -> ClientInfo {
    ClientInfo {
        app: "hail-desktop".to_owned(),
        version: "1.0.0".to_owned(),
        core: "1.0.0".to_owned(),
        platform: Platform::Macos,
        caps: Vec::new(),
    }
}

struct Server {
    url: Url,
    connections: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_request(stream: &mut TcpStream) -> bool {
    let mut seen = Vec::new();
    let mut chunk = [0u8; 1024];
    while !seen.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return false,
            Ok(read) => seen.extend_from_slice(&chunk[..read]),
        }
    }
    true
}

async fn serve(mut stream: TcpStream, answered: usize) {
    let mut count = 0;
    while read_request(&mut stream).await {
        if count == answered {
            std::future::pending::<()>().await;
        }
        count += 1;
        if stream.write_all(REPLY).await.is_err() {
            return;
        }
    }
}

async fn server(first_connection_answers: usize) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&connections);
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let answered = match counted.fetch_add(1, Ordering::SeqCst) {
                0 => first_connection_answers,
                _ => usize::MAX,
            };
            tokio::spawn(serve(stream, answered));
        }
    });
    Server {
        url: Url::parse(&format!("http://127.0.0.1:{port}/profile")).unwrap(),
        connections,
        task,
    }
}

fn http() -> Http {
    Http::with_request_timeout(Transport::TlsOrLoopbackHttp, &client_info(), SHORT_TIMEOUT).unwrap()
}

#[tokio::test]
async fn a_silent_pooled_connection_times_out_and_the_next_request_dials_again() {
    let server = server(1).await;
    let http = http();
    http.get(&server.url, "profile").await.unwrap();
    let started = tokio::time::Instant::now();
    let stalled = tokio::time::timeout(GUARD, http.get(&server.url, "profile"))
        .await
        .expect("a silent connection was never given up")
        .map(|reply| reply.status);
    assert!(
        matches!(
            stalled,
            Err(AuthError::Transport {
                kind: TransportKind::Timeout,
                ..
            })
        ),
        "{stalled:?}"
    );
    assert!(started.elapsed() < SHORT_TIMEOUT * 3);
    http.get(&server.url, "profile").await.unwrap();
    assert_eq!(server.connections.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn resetting_connections_drops_the_idle_pool() {
    let server = server(usize::MAX).await;
    let http = http();
    http.get(&server.url, "profile").await.unwrap();
    http.get(&server.url, "profile").await.unwrap();
    assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    http.reset_connections().unwrap();
    http.get(&server.url, "profile").await.unwrap();
    assert_eq!(server.connections.load(Ordering::SeqCst), 2);
}
