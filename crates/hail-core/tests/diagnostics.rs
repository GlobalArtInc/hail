mod common;

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::TempDir;
use hail_core::diagnostics::{
    BundleInfo, DiagnosticsError, LOG_FILE, MAX_BUNDLE_BYTES, NumberPolicy, ROTATED_LOG_FILE,
    SipDirection,
};
use hail_core::{Core, CoreConfig};
use tracing::Level;

const DIGEST_RESPONSE: &str = "0f3d9c2a7b41e8865d0c1a2b3c4d5e6f";
const SDES_KEY: &str = "UFJJVkFURV9TREVTX0tFWV9GT1JfVEVTVElORzEyMw";
const URL_TOKEN: &str = "tok_7HqLpW2xV9mZ4nB8cR1s";
const BEARER: &str = "brr_K3jD8fH2qL6pX0wZ5vN9";
const PASSWORD: &str = "pw_Tq4mZ8xLr2Vn";
const OLD_LOG_SECRET: &str = "legacy_R5tY7uI9oP1aS3dF";
const CALLEE: &str = "79991234567";

fn secrets() -> [&'static str; 6] {
    [
        DIGEST_RESPONSE,
        SDES_KEY,
        URL_TOKEN,
        BEARER,
        PASSWORD,
        OLD_LOG_SECRET,
    ]
}

fn register() -> String {
    format!(
        "REGISTER sip:pbx.example SIP/2.0\r\n\
         Authorization: Digest username=\"alice\", response=\"{DIGEST_RESPONSE}\"\r\n\
         Content-Length: 0\r\n\r\n\
         a=crypto:1 AES_CM_128_HMAC_SHA1_80 inline:{SDES_KEY}\r\n"
    )
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

fn log_with_secrets(core: &Core) {
    let diagnostics = core.diagnostics();
    let writer = diagnostics.open_log_writer().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(writer.clone())
        .finish();
    let trace = diagnostics.sip_trace();
    tracing::subscriber::with_default(subscriber, || {
        tracing::trace!(sip = ?register(), "outgoing");
        tracing::debug!(
            url = %format!("https://hail.example/v1/events?access_token={URL_TOKEN}"),
            "connect"
        );
        tracing::info!("header Authorization: Bearer {BEARER}");
        tracing::warn!(password = PASSWORD, "challenge step");
        tracing::info!("dialling sip:+{CALLEE}@pbx.example");
        assert!(trace.record(SipDirection::Sent, &register()));
    });
    assert_eq!(writer.failed_records(), 0);
}

#[tokio::test]
async fn exported_bundle_contains_no_secret_from_logs_settings_or_the_database() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let diagnostics = core.diagnostics();
    assert_eq!(diagnostics.redactor().number_policy(), NumberPolicy::Mask);
    diagnostics.sip_trace().enable().await.unwrap();
    let settings = core.settings();
    settings
        .set("account.sip_password", PASSWORD)
        .await
        .unwrap();
    settings
        .set("server.events_url", format!("wss://h/e?token={URL_TOKEN}"))
        .await
        .unwrap();
    settings.set("ui.theme", "dark").await.unwrap();
    log_with_secrets(&core);
    let logs = diagnostics.log_dir();
    let current = std::fs::read(logs.join(LOG_FILE)).unwrap();
    for secret in secrets() {
        assert!(!contains(&current, secret), "{secret} reached the log file");
    }
    let legacy = format!(
        "old line Proxy-Authorization: Digest response=\"{OLD_LOG_SECRET}\"\n{}\n",
        STANDARD.encode(format!("token={OLD_LOG_SECRET}"))
    );
    std::fs::write(logs.join(ROTATED_LOG_FILE), legacy).unwrap();
    let destination = dir.path().join("export").join("bundle.tar");
    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();

    let summary = diagnostics
        .export_bundle(&BundleInfo::new("0.1.0"), &destination)
        .await
        .unwrap();

    let bundle = std::fs::read(&destination).unwrap();
    assert_eq!(summary.bytes, bundle.len() as u64);
    for secret in secrets() {
        assert!(!contains(&bundle, secret), "{secret} reached the bundle");
    }
    assert!(!contains(&bundle, "SQLite format 3"));
    assert!(!contains(&bundle, &CALLEE[..9]));
    for expected in [
        "hail-diagnostics/manifest.json",
        "hail-diagnostics/settings.txt",
        "hail-diagnostics/logs/hail.log",
        "hail-diagnostics/logs/hail.log.1",
        "ui.theme = \"dark\"",
        "\"core_version\"",
        "\"number_policy\": \"mask\"",
        "dialling sip:+",
        "outgoing",
    ] {
        assert!(contains(&bundle, expected), "{expected} is missing");
    }
    core.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn log_directory_log_file_and_bundle_are_private_to_the_user() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let diagnostics = core.diagnostics();
    let writer = diagnostics.open_log_writer().unwrap();
    let subscriber = tracing_subscriber::fmt().with_writer(writer).finish();
    tracing::subscriber::with_default(subscriber, || tracing::info!("started"));
    let destination = dir.path().join("private.tar");

    diagnostics
        .export_bundle(&BundleInfo::new("0.1.0"), &destination)
        .await
        .unwrap();

    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(diagnostics.log_dir()), 0o700);
    assert_eq!(mode(&diagnostics.log_dir().join(LOG_FILE)), 0o600);
    assert_eq!(mode(&destination), 0o600);
    core.shutdown().await.unwrap();
}

async fn rejected(core: &Core, path: &Path) -> DiagnosticsError {
    core.diagnostics()
        .export_bundle(&BundleInfo::new("0.1.0"), path)
        .await
        .unwrap_err()
}

#[tokio::test]
async fn bundle_is_written_only_to_a_new_tar_file_at_a_plain_absolute_path() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let existing = dir.path().join("existing.tar");
    std::fs::write(&existing, b"keep me").unwrap();

    for path in [
        Path::new("relative.tar").to_owned(),
        dir.path().join("sub").join("..").join("up.tar"),
        dir.path().join("bundle.zip"),
    ] {
        assert!(matches!(
            rejected(&core, &path).await,
            DiagnosticsError::InvalidDestination(_)
        ));
        assert!(!path.exists());
    }
    let missing = dir.path().join("missing-dir").join("bundle.tar");
    assert!(matches!(
        rejected(&core, &missing).await,
        DiagnosticsError::Io { .. }
    ));
    assert!(matches!(
        rejected(&core, &existing).await,
        DiagnosticsError::Io { .. }
    ));
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn export_of_logs_larger_than_the_bundle_limit_stays_within_eight_mebibytes() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let diagnostics = core.diagnostics();
    std::fs::create_dir_all(diagnostics.log_dir()).unwrap();
    let line = "ordinary call event line kept for the bundle size check\n";
    let log = line.repeat(MAX_BUNDLE_BYTES / line.len() + 4096);
    std::fs::write(diagnostics.log_dir().join(LOG_FILE), &log).unwrap();
    let destination = dir.path().join("large.tar");

    let summary = diagnostics
        .export_bundle(&BundleInfo::new("0.1.0"), &destination)
        .await
        .unwrap();

    let written = std::fs::metadata(&destination).unwrap().len();
    assert!(summary.logs_truncated);
    assert_eq!(written, summary.bytes);
    assert!(written <= MAX_BUNDLE_BYTES as u64, "{written} bytes");
    assert!(
        written > (MAX_BUNDLE_BYTES - 64 * 1024) as u64,
        "{written} bytes"
    );
    core.shutdown().await.unwrap();
}
