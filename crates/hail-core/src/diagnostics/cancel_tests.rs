use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::bundle;
use super::cancel;

#[tokio::test]
async fn dropping_the_export_future_tells_the_running_blocking_work_to_stop() {
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let (seen_tx, seen_rx) = mpsc::channel();
    let task = tokio::spawn(cancel::run_blocking(move |cancelled: &AtomicBool| {
        started_tx.send(()).unwrap();
        go_rx.recv().unwrap();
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
async fn finished_work_is_returned_without_a_cancel_signal() {
    let seen = cancel::run_blocking(|cancelled: &AtomicBool| Ok(cancelled.load(Ordering::Acquire)))
        .await
        .unwrap();

    assert!(!seen);
}

#[test]
fn cancelled_write_leaves_no_bundle_file_behind() {
    let dir = std::env::temp_dir().join(format!("hail-cancel-unit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bundle.tar");
    let cancelled = AtomicBool::new(true);

    let refused = bundle::write_new(&path, &[0; 1024], &cancelled);

    assert!(refused.is_err());
    assert!(!path.exists());
    bundle::write_new(&path, &[0; 1024], &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap().len(), 1024);
    std::fs::remove_dir_all(&dir).unwrap();
}
