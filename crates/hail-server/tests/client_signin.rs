mod common;
mod server_support;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use common::TestDb;
use hail_core::auth::{
    AuthClient, AuthConfig, AuthDeps, Availability, BrowserOpenError, BrowserOpener, CallbackPages,
    ChallengeProgress, ManualClock, MemorySecretStore, RedirectMode, Server as Discovered, Session,
    SignInFlow, SrvFuture, SrvLookup, Transport,
};
use hail_proto::Secret;
use hail_proto::auth::{ClientId, FieldKind};
use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use server_support::Server;
use tokio::task::JoinSet;
use url::{Url, form_urlencoded};

const DEV: &[(&str, &str)] = &[("HAIL_DEV_MODE", "1")];
const DEV_PASSWORD: &str = "admin";
const DONE: &str = "signed in, return to Hail";
const EXPIRED: Duration = Duration::from_secs(11 * 60);
const HTTP_HEAD_END: &str = "\r\n\r\n";

struct NoSrv;

impl SrvLookup for NoSrv {
    fn lookup<'a>(&'a self, _name: &'a str) -> SrvFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn exchange(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

fn status(answer: &str) -> u16 {
    answer.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn header<'a>(answer: &'a str, name: &str) -> Option<&'a str> {
    let head = answer.split(HTTP_HEAD_END).next()?;
    head.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn hidden(page: &str, name: &str) -> String {
    let marker = format!("name=\"{name}\" value=\"");
    let start = page.find(&marker).unwrap() + marker.len();
    let end = page[start..].find('"').unwrap() + start;
    page[start..end].to_owned()
}

#[derive(Default)]
struct HostedPage {
    run: Mutex<Option<JoinHandle<(Url, String)>>>,
}

struct NoBrowser;

impl BrowserOpener for NoBrowser {
    fn open(&self, _url: &Url) -> Result<(), BrowserOpenError> {
        Err(BrowserOpenError(
            "the challenge flow opens no browser".to_owned(),
        ))
    }
}

fn drive(url: &Url) -> (Url, String) {
    let issuer = url.origin().ascii_serialization();
    let port = url.port().unwrap();
    let host = format!("127.0.0.1:{port}");
    let target = format!("{}?{}", url.path(), url.query().unwrap());
    let page = exchange(
        port,
        &format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    );
    assert_eq!(status(&page), 200, "{page}");
    let mut form = form_urlencoded::Serializer::new(String::new());
    for name in ["client_id", "auth_session", "csrf_token"] {
        form.append_pair(name, &hidden(&page, name));
    }
    let form = form
        .append_pair("username", DEV_PASSWORD)
        .append_pair("password", DEV_PASSWORD)
        .finish();
    let posted = exchange(
        port,
        &format!(
            "POST /oauth/authorize HTTP/1.1\r\nHost: {host}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\
             Sec-Fetch-Site: same-origin\r\nOrigin: {issuer}\r\nConnection: close\r\n\r\n{form}",
            form.len()
        ),
    );
    assert_eq!(
        status(&posted),
        303,
        "{}",
        posted.split(HTTP_HEAD_END).next().unwrap()
    );
    let location = Url::parse(header(&posted, "location").unwrap()).unwrap();
    let callback_port = location.port().unwrap();
    let callback = exchange(
        callback_port,
        &format!(
            "GET {}?{} HTTP/1.1\r\nHost: 127.0.0.1:{callback_port}\r\nConnection: close\r\n\r\n",
            location.path(),
            location.query().unwrap()
        ),
    );
    (location, callback)
}

impl BrowserOpener for HostedPage {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        let url = url.clone();
        *self.run.lock().unwrap() = Some(std::thread::spawn(move || drive(&url)));
        Ok(())
    }
}

struct Lab {
    database: TestDb,
    server: Server,
    clock: Arc<ManualClock>,
    client: AuthClient,
}

impl Lab {
    async fn start(browser: Arc<dyn BrowserOpener>) -> Lab {
        let database = TestDb::create().await;
        let mut server = Server::spawn(&database.url, DEV);
        server.wait_until_ready().await;
        let clock = Arc::new(ManualClock::new());
        let config = AuthConfig {
            client_id: ClientId::Desktop,
            client_info: ClientInfo {
                app: "hail-desktop".to_owned(),
                version: "1.0.0".to_owned(),
                core: "1.0.0".to_owned(),
                platform: Platform::Macos,
                caps: Vec::new(),
            },
            transport: Transport::TlsOrLoopbackHttp,
            callback_pages: CallbackPages {
                success: DONE.to_owned(),
                failure: "sign-in failed".to_owned(),
            },
            browser_timeout: Duration::from_secs(60),
            redirect: RedirectMode::Loopback,
        };
        let deps = AuthDeps {
            secrets: Arc::new(MemorySecretStore::new()),
            clock: clock.clone(),
            browser,
            srv: Arc::new(NoSrv),
        };
        Lab {
            database,
            server,
            clock,
            client: AuthClient::new(config, deps).unwrap(),
        }
    }

    fn issuer(&self) -> String {
        format!("http://127.0.0.1:{}", self.server.port)
    }

    async fn discover(&self) -> Discovered {
        let server = self.client.discover(&self.issuer()).await.unwrap();
        assert!(server.dev_mode());
        let methods = server.methods();
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0].id.as_deref(), Some("local"));
        assert_eq!(
            methods[0].availability,
            Availability::Available(SignInFlow::Challenge)
        );
        server
    }

    async fn api_status(&self, access: &Secret) -> u16 {
        let port = self.server.port;
        let request = format!(
            "GET /api/v1/me/device HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Authorization: Bearer {}\r\n\
             Hail-Client: app=\"hail-desktop\", version=\"1.0.0\", core=\"1.0.0\", platform=macos\r\n\
             Connection: close\r\n\r\n",
            access.expose()
        );
        tokio::task::spawn_blocking(move || status(&exchange(port, &request)))
            .await
            .unwrap()
    }

    async fn finish(self) {
        self.server.stop();
        self.database.drop_database().await;
    }
}

async fn refresh_together(session: &Session, calls: usize) -> Vec<String> {
    let mut tasks = JoinSet::new();
    for _ in 0..calls {
        let session = session.clone();
        tasks.spawn(async move { session.access_token().await.unwrap().expose().to_owned() });
    }
    tasks.join_all().await
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_signs_in_through_the_challenge_and_refreshes_once_for_twenty_callers() {
    let lab = Lab::start(Arc::new(NoBrowser)).await;
    let server = lab.discover().await;
    let mut signin = lab.client.challenge(&server, "local").unwrap();
    let ChallengeProgress::Step(prompt) = signin.begin().await.unwrap() else {
        panic!("expected the first step");
    };
    assert_eq!(prompt.step, "credentials");
    let inputs: BTreeMap<String, Secret> = prompt
        .fields
        .iter()
        .map(|field| {
            assert!(matches!(field.kind, FieldKind::Text | FieldKind::Secret));
            (field.name.clone(), Secret::new(DEV_PASSWORD))
        })
        .collect();
    let ChallengeProgress::SignedIn(session) = signin.answer(inputs).await.unwrap() else {
        panic!("expected a session");
    };
    assert!(session.device_id().is_some());
    let first = session.access_token().await.unwrap();
    assert_eq!(lab.api_status(&first).await, 200);

    lab.clock.advance(EXPIRED);
    let tokens = refresh_together(&session, 20).await;
    assert!(tokens.iter().all(|token| token == &tokens[0]));
    assert_ne!(tokens[0], first.expose());
    let refreshed = Secret::new(tokens[0].clone());
    assert_eq!(lab.api_status(&refreshed).await, 200);

    session.sign_out().await.unwrap();
    assert_eq!(lab.api_status(&refreshed).await, 401);
    assert!(lab.client.restore(&server).await.unwrap().is_none());
    lab.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_signs_in_through_the_hosted_page_and_the_loopback_listener() {
    let page = Arc::new(HostedPage::default());
    let lab = Lab::start(page.clone()).await;
    let server = lab.discover().await;
    let signin = lab.client.browser(&server, "local").await.unwrap();
    let listen = signin.listen_addr();
    let session = signin.complete().await.unwrap();
    let (location, callback) = page.run.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(
        location.origin(),
        Url::parse(&format!("http://{listen}")).unwrap().origin()
    );
    assert_eq!(location.path(), "/cb");
    assert_eq!(status(&callback), 200);
    assert!(callback.ends_with(DONE));
    assert!(session.device_id().is_some());
    let access = session.access_token().await.unwrap();
    assert_eq!(lab.api_status(&access).await, 200);
    session.sign_out().await.unwrap();
    assert_eq!(lab.api_status(&access).await, 401);
    lab.finish().await;
}
