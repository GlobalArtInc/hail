use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::bridge::StopOutcome;
use crate::test_client;
use crate::test_support::ScratchDir;

const STOP: Duration = Duration::from_secs(5);
const HELD: Duration = Duration::from_secs(5);

struct Scripted {
    answer: Picked,
    names: Mutex<Vec<String>>,
}

impl SavePicker for Scripted {
    fn pick(&self, default_name: &str) -> Picked {
        self.names.lock().unwrap().push(default_name.to_owned());
        self.answer.clone()
    }
}

fn scripted(answer: Picked) -> (Exporter, Arc<Scripted>) {
    let picker = Arc::new(Scripted {
        answer,
        names: Mutex::default(),
    });
    (Exporter::new(picker.clone()), picker)
}

struct Held {
    entered: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    release: Mutex<mpsc::Receiver<()>>,
    calls: AtomicUsize,
    released: AtomicBool,
}

impl SavePicker for Held {
    fn pick(&self, _: &str) -> Picked {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(entered) = self.entered.lock().unwrap().take() {
            let _ = entered.send(());
        }
        let released = self.release.lock().unwrap().recv_timeout(HELD).is_ok();
        self.released.store(released, Ordering::SeqCst);
        Picked::Closed
    }
}

fn held() -> (
    Exporter,
    Arc<Held>,
    tokio::sync::oneshot::Receiver<()>,
    mpsc::Sender<()>,
) {
    let (entered, on_entry) = tokio::sync::oneshot::channel();
    let (release, released) = mpsc::channel();
    let picker = Arc::new(Held {
        entered: Mutex::new(Some(entered)),
        release: Mutex::new(released),
        calls: AtomicUsize::new(0),
        released: AtomicBool::new(false),
    });
    (Exporter::new(picker.clone()), picker, on_entry, release)
}

async fn started(dir: &ScratchDir) -> SharedBridge {
    let bridge = test_client::bridge(dir);
    bridge.start().await.unwrap();
    bridge
}

fn out_dir(dir: &ScratchDir) -> PathBuf {
    let out = dir.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    out
}

fn entries(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn the_default_name_is_the_utc_time_of_the_export() {
    let at = |seconds| bundle_name(UNIX_EPOCH + Duration::from_secs(seconds));
    assert_eq!(at(0), "hail-diagnostics-19700101-000000.tar");
    assert_eq!(at(1_796_638_500), "hail-diagnostics-20261207-101500.tar");
    assert_eq!(at(1_709_251_199), "hail-diagnostics-20240229-235959.tar");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bundle_goes_where_the_dialog_points_and_only_its_name_comes_back() {
    let dir = ScratchDir::new("export-saved");
    let bridge = started(&dir).await;
    let out = out_dir(&dir);
    let path = out.join("support-case.tar");
    let (exporter, picker) = scripted(Picked::Chosen(path.clone()));

    let answer = exporter
        .export(&bridge, UNIX_EPOCH + Duration::from_secs(1_796_638_500))
        .await
        .unwrap();

    let written = std::fs::metadata(&path).unwrap().len();
    assert_eq!(
        answer,
        json!({ "fileName": "support-case.tar", "bytes": written, "logsTruncated": false })
    );
    assert!(!answer.to_string().contains(&*out.to_string_lossy()));
    assert_eq!(
        *picker.names.lock().unwrap(),
        ["hail-diagnostics-20261207-101500.tar"]
    );
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_dialog_is_cancelled_and_writes_nothing() {
    let dir = ScratchDir::new("export-closed");
    let bridge = started(&dir).await;
    let out = out_dir(&dir);
    let (exporter, _) = scripted(Picked::Closed);

    assert_eq!(
        exporter.export(&bridge, SystemTime::now()).await,
        Err(ErrorCode::Cancelled)
    );
    let (unusable, _) = scripted(Picked::Unusable);
    assert_eq!(
        unusable.export(&bridge, SystemTime::now()).await,
        Err(ErrorCode::Failed)
    );
    assert_eq!(entries(&out), 0);
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_existing_name_is_refused_and_left_as_it_was() {
    let dir = ScratchDir::new("export-exists");
    let bridge = started(&dir).await;
    let out = out_dir(&dir);
    let taken = out.join("taken.tar");
    std::fs::write(&taken, b"earlier bundle").unwrap();
    let (exporter, _) = scripted(Picked::Chosen(taken.clone()));

    assert_eq!(
        exporter.export(&bridge, SystemTime::now()).await,
        Err(ErrorCode::AlreadyExists)
    );
    assert_eq!(std::fs::read(&taken).unwrap(), b"earlier bundle");
    assert_eq!(entries(&out), 1);
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_dialog_opens_before_the_core_runs() {
    let dir = ScratchDir::new("export-idle");
    let bridge = test_client::bridge(&dir);
    let (exporter, picker) = scripted(Picked::Closed);

    assert_eq!(
        exporter.export(&bridge, SystemTime::now()).await,
        Err(ErrorCode::Unavailable)
    );
    assert!(picker.names.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_dialog_waits_off_the_async_runtime_and_a_second_export_is_busy() {
    let dir = ScratchDir::new("export-busy");
    let bridge = started(&dir).await;
    let (exporter, picker, on_entry, release) = held();

    let (first, second) = tokio::join!(exporter.export(&bridge, SystemTime::now()), async {
        on_entry.await.unwrap();
        let second = exporter.export(&bridge, SystemTime::now()).await;
        release.send(()).unwrap();
        second
    });

    assert_eq!(second, Err(ErrorCode::Busy));
    assert_eq!(first, Err(ErrorCode::Cancelled));
    assert!(
        picker.released.load(Ordering::SeqCst),
        "the dialog blocked the task that awaits it"
    );
    assert_eq!(picker.calls.load(Ordering::SeqCst), 1);
    release.send(()).unwrap();
    assert_eq!(
        exporter.export(&bridge, SystemTime::now()).await,
        Err(ErrorCode::Cancelled),
        "the busy flag is released after the first export"
    );
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}
