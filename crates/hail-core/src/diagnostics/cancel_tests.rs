use std::fs::File;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::DiagnosticsError;
use super::bundle_file::{self, DurableWrite, WRITE_CHUNK};
use super::cancel;
use super::test_dir::TempDir;

#[tokio::test]
async fn dropping_the_export_future_tells_the_running_blocking_work_to_stop() {
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let (seen_tx, seen_rx) = mpsc::channel();
    let task = tokio::spawn(cancel::run_blocking(move |cancelled: &AtomicBool| {
        started_tx.send(()).unwrap();
        go_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        seen_tx.send(cancelled.load(Ordering::Acquire)).unwrap();
        Ok(())
    }));
    started_rx.await.unwrap();

    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    go_tx.send(()).unwrap();

    let seen = tokio::task::spawn_blocking(move || seen_rx.recv_timeout(Duration::from_secs(30)))
        .await
        .unwrap()
        .unwrap();
    assert!(seen);
}

#[tokio::test]
async fn the_bundle_is_built_off_the_async_runtime_thread() {
    let runtime_thread = std::thread::current().id();

    let work_thread = cancel::run_blocking(|_: &AtomicBool| Ok(std::thread::current().id()))
        .await
        .unwrap();

    assert_ne!(work_thread, runtime_thread);
}

#[tokio::test]
async fn finished_work_is_returned_without_a_cancel_signal() {
    let seen = cancel::run_blocking(|cancelled: &AtomicBool| Ok(cancelled.load(Ordering::Acquire)))
        .await
        .unwrap();

    assert!(!seen);
}

#[test]
fn cancelled_write_leaves_no_bundle_file_behind() {
    let dir = TempDir::new("cancel-unit");
    let path = dir.path().join("bundle.tar");
    let cancelled = AtomicBool::new(true);

    let mut opened = false;

    let refused = bundle_file::write_new_through(&path, &[0; 1024], &cancelled, |file| {
        opened = true;
        file
    });

    assert!(refused.is_err());
    assert!(!opened);
    assert!(!path.exists());
    bundle_file::write_new(&path, &[0; 1024], &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap().len(), 1024);
}

struct CancellingFile<'a> {
    file: File,
    cancelled: &'a AtomicBool,
    written: &'a AtomicUsize,
    cancel_on_sync: bool,
}

impl Write for CancellingFile<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buf)?;
        self.written.fetch_add(written, Ordering::Relaxed);
        if !self.cancel_on_sync {
            self.cancelled.store(true, Ordering::Release);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl DurableWrite for CancellingFile<'_> {
    fn sync(&mut self) -> io::Result<()> {
        if self.cancel_on_sync {
            self.cancelled.store(true, Ordering::Release);
        }
        self.file.sync_all()
    }
}

fn cancel_while_writing(test: &str, cancel_on_sync: bool) -> (Result<(), DiagnosticsError>, usize) {
    let dir = TempDir::new(&format!("cancel-{test}"));
    let path = dir.path().join("bundle.tar");
    let cancelled = AtomicBool::new(false);
    let written = AtomicUsize::new(0);

    let result =
        bundle_file::write_new_through(&path, &vec![7; 3 * WRITE_CHUNK], &cancelled, |file| {
            CancellingFile {
                file,
                cancelled: &cancelled,
                written: &written,
                cancel_on_sync,
            }
        });

    assert!(!path.exists(), "{test} left {}", path.display());
    (result, written.load(Ordering::Relaxed))
}

#[test]
fn cancel_between_chunks_stops_writing_and_removes_the_partial_file() {
    let (result, written) = cancel_while_writing("chunks", false);

    let Err(DiagnosticsError::Io { source, .. }) = result else {
        panic!("expected a cancelled write, got {result:?}");
    };
    assert_eq!(source.kind(), io::ErrorKind::Interrupted);
    assert_eq!(written, WRITE_CHUNK);
}

#[test]
fn cancel_during_the_final_sync_removes_the_complete_file() {
    let (result, written) = cancel_while_writing("sync", true);

    let Err(DiagnosticsError::Io { source, .. }) = result else {
        panic!("expected a cancelled write, got {result:?}");
    };
    assert_eq!(source.kind(), io::ErrorKind::Interrupted);
    assert_eq!(written, 3 * WRITE_CHUNK);
}
