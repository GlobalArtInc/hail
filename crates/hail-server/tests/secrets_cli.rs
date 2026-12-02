mod common;

use std::fs::File;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output};
use std::time::{Duration, Instant};

use common::TestDb;
use common::secrets::{KEK_A, KEK_B, assert_no_key_material, kek_id, store};
use hail_server::secrets::SecretStore;
use hail_server::store;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const UNREACHABLE_DB: &str = "postgres://hail:hail@127.0.0.1:1/hail";

fn hail(args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hail-server"))
        .args(args)
        .env_clear()
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn key_file(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    path
}

#[test]
fn serve_does_not_start_without_a_valid_key_encryption_key() {
    let dir = tempfile::tempdir().unwrap();
    let base = [
        ("HAIL_DATABASE_URL", UNREACHABLE_DB),
        ("HAIL_SERVER_PUBLIC_URL", "http://127.0.0.1:8080"),
    ];
    let missing = hail(&["serve"], &base);
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        text(&missing).contains("secrets.kek or secrets.kek_file"),
        "{}",
        text(&missing)
    );

    let truncated = &KEK_A[..40];
    let malformed = hail(
        &["serve"],
        &[base[0], base[1], ("HAIL_SECRETS_KEK", truncated)],
    );
    assert_eq!(malformed.status.code(), Some(1));
    let printed = text(&malformed);
    assert!(
        printed.contains("secrets.kek must be exactly 32 bytes"),
        "{printed}"
    );
    assert!(!printed.contains(truncated));

    let url_safe = KEK_B.replace('+', "-").replace('/', "_");
    let file = key_file(dir.path(), "kek", &url_safe);
    let file_text = file.to_str().unwrap();
    let from_file = hail(
        &["serve"],
        &[base[0], base[1], ("HAIL_SECRETS_KEK_FILE", file_text)],
    );
    assert_eq!(from_file.status.code(), Some(1));
    let printed = text(&from_file);
    assert!(
        printed.contains(file_text) && !printed.contains(&url_safe[..30]),
        "{printed}"
    );
}

#[cfg(unix)]
#[test]
fn keys_generate_writes_a_private_file_and_never_overwrites_it() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kek");
    let out = path.to_str().unwrap();
    let created = hail(&["keys", "generate", "--out", out], &[]);
    assert!(created.status.success(), "{}", text(&created));
    let key = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!text(&created).contains(key.trim()));
    assert!(text(&created).contains(&kek_id(key.trim())));

    let again = hail(&["keys", "generate", "--out", out], &[]);
    assert_eq!(again.status.code(), Some(1));
    assert!(
        text(&again).contains("refusing to overwrite"),
        "{}",
        text(&again)
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), key);
}

struct Server {
    child: Child,
    port: u16,
    log: PathBuf,
}

impl Server {
    fn spawn(database_url: &str, env: &[(&str, &str)], dir: &Path) -> Server {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let log = dir.join(format!("server-{port}.log"));
        File::create(&log).unwrap();
        let stdout = File::options().append(true).open(&log).unwrap();
        let stderr = stdout.try_clone().unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_hail-server"))
            .arg("serve")
            .env_clear()
            .env("HAIL_DATABASE_URL", database_url)
            .env("HAIL_SERVER_LISTEN", format!("127.0.0.1:{port}"))
            .env("HAIL_SERVER_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
            .env("HAIL_SERVER_DRAIN_SECS", "0")
            .env("HAIL_LOG_FORMAT", "text")
            .envs(env.iter().copied())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .unwrap();
        Server { child, port, log }
    }

    fn output(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    async fn ready(&self) -> bool {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", self.port)).await else {
            return false;
        };
        let request = "GET /readyz HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n";
        if stream.write_all(request.as_bytes()).await.is_err() {
            return false;
        }
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response).await;
        response.starts_with("HTTP/1.1 200")
    }

    async fn exit_or_ready(&mut self) -> Option<ExitStatus> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Some(status);
            }
            if self.ready().await {
                return None;
            }
            if Instant::now() > deadline {
                let _ = self.child.kill();
                panic!("server neither exited nor became ready:\n{}", self.output());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn stop(mut self) -> ExitStatus {
        let killed = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        self.child.wait().unwrap()
    }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn serve_refuses_keys_that_do_not_open_the_stored_secrets() {
    let (database, pool) = TestDb::migrated().await;
    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    store(&pool, KEK_A, &[])
        .put(&scope, "sip_account", b"pbx-password-91c2")
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let old = key_file(dir.path(), "old", KEK_A);
    let new = key_file(dir.path(), "new", &format!("{KEK_B}\n"));

    let mut wrong = Server::spawn(&database.url, &[("HAIL_SECRETS_KEK", KEK_B)], dir.path());
    let exit = wrong.exit_or_ready().await;
    let printed = wrong.output();
    assert_eq!(exit.and_then(|status| status.code()), Some(1), "{printed}");
    assert!(printed.contains(&kek_id(KEK_A)), "{printed}");
    assert!(!printed.contains("pbx-password-91c2"));
    assert_no_key_material(&printed);

    let mut right = Server::spawn(
        &database.url,
        &[
            ("HAIL_SECRETS_KEK_FILE", new.to_str().unwrap()),
            ("HAIL_SECRETS_PREVIOUS_KEKS_FILES", old.to_str().unwrap()),
        ],
        dir.path(),
    );
    assert!(right.exit_or_ready().await.is_none(), "{}", right.output());
    let printed = right.output();
    assert!(printed.contains("keys rotate"), "{printed}");
    assert!(right.stop().success());
    assert_no_key_material(&printed);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn keys_commands_report_rotate_and_check_without_printing_keys() {
    let (database, pool) = TestDb::migrated().await;
    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    let old_store = store(&pool, KEK_A, &[]);
    for _ in 0..3 {
        old_store.put(&scope, "sip_account", b"pw").await.unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let old = key_file(dir.path(), "old", KEK_A);
    let new = key_file(dir.path(), "new", KEK_B);
    let (old, new) = (old.to_str().unwrap(), new.to_str().unwrap());
    let db = ("HAIL_DATABASE_URL", database.url.as_str());
    let both = [
        db,
        ("HAIL_SECRETS_KEK_FILE", new),
        ("HAIL_SECRETS_PREVIOUS_KEKS_FILES", old),
    ];
    let (a, b) = (kek_id(KEK_A), kek_id(KEK_B));

    let status = hail(&["keys", "status"], &both);
    assert!(status.status.success(), "{}", text(&status));
    assert!(text(&status).contains(&format!("{a} wraps 3 secrets (previous)")));
    assert!(text(&status).contains(&format!("current key encryption key: {b}")));

    let rotated = hail(&["keys", "rotate"], &both);
    assert!(rotated.status.success(), "{}", text(&rotated));
    assert!(text(&rotated).contains(&format!(
        "re-wrapped 3 secrets under key encryption key {b}"
    )));

    let checked = hail(&["keys", "check"], &[db, ("HAIL_SECRETS_KEK_FILE", new)]);
    assert!(checked.status.success(), "{}", text(&checked));
    let refused = hail(&["keys", "check"], &[db, ("HAIL_SECRETS_KEK_FILE", old)]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(text(&refused).contains(&b), "{}", text(&refused));

    for output in [&status, &rotated, &checked, &refused] {
        assert_no_key_material(&text(output));
    }
    pool.close().await;
    database.drop_database().await;
}
