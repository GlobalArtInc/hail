use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::Value;
use tokio::sync::oneshot;

use super::tests::Harness;
use crate::error::ErrorCode;
use crate::request::{ExportTarget, Request};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Out(PathBuf);

impl Out {
    fn new() -> Out {
        let path = std::env::temp_dir().join(format!(
            "hail-client-export-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Out(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn export(harness: &mut Harness, path: &Path) -> Result<Value, ErrorCode> {
    let (reply, answer) = oneshot::channel();
    let target = ExportTarget::new(path.to_path_buf(), "1.2.3");
    harness
        .actor
        .execute(Request::DiagnosticsExportTo(target), reply);
    harness.drive(answer).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_answers_the_file_name_size_and_truncation_only() {
    let mut harness = Harness::start().await;
    let out = Out::new();
    let path = out.join("hail-diagnostics-20261207-101500.tar");

    let answer = export(&mut harness, &path).await.unwrap();

    let written = std::fs::metadata(&path).unwrap().len();
    let object = answer.as_object().unwrap();
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["bytes", "fileName", "logsTruncated"]);
    assert_eq!(object["fileName"], "hail-diagnostics-20261207-101500.tar");
    assert_eq!(object["bytes"], written);
    assert_eq!(object["logsTruncated"], false);
    let directory = out.0.to_string_lossy().into_owned();
    assert!(!answer.to_string().contains(&directory), "{answer}");
    harness.stop().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_read_or_write_the_bundle_file() {
    use std::os::unix::fs::PermissionsExt;

    let mut harness = Harness::start().await;
    let out = Out::new();
    let path = out.join("hail-diagnostics-20261207-101600.tar");

    export(&mut harness, &path).await.unwrap();

    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_existing_file_or_symlink_at_the_name_is_never_overwritten() {
    let mut harness = Harness::start().await;
    let out = Out::new();
    let existing = out.join("taken.tar");
    std::fs::write(&existing, b"keep me").unwrap();
    let target = out.join("target.txt");
    std::fs::write(&target, b"outside").unwrap();
    let link = out.join("link.tar");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    assert_eq!(
        export(&mut harness, &existing).await,
        Err(ErrorCode::AlreadyExists)
    );
    assert_eq!(
        export(&mut harness, &link).await,
        Err(ErrorCode::AlreadyExists)
    );

    assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");
    assert_eq!(std::fs::read(&target).unwrap(), b"outside");
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_destination_the_core_refuses_creates_nothing() {
    let mut harness = Harness::start().await;
    let out = Out::new();
    let cases = [
        PathBuf::from("relative.tar"),
        out.join("sub/../escape.tar"),
        out.join("bundle.zip"),
    ];
    for path in &cases {
        assert_eq!(
            export(&mut harness, path).await,
            Err(ErrorCode::InvalidArgument),
            "{}",
            path.display()
        );
    }
    assert_eq!(
        export(&mut harness, &out.join("missing/bundle.tar")).await,
        Err(ErrorCode::Failed)
    );
    assert!(!Path::new("relative.tar").exists());
    assert_eq!(std::fs::read_dir(&out.0).unwrap().count(), 0);
    harness.stop().await;
}
