mod common;

use std::sync::mpsc;
use std::time::Duration;

use common::TempDir;
use hail_core::{Core, CoreConfig, CoreError};

struct NotifyOnDrop(mpsc::Sender<()>);

impl Drop for NotifyOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_completes_even_with_a_task_that_never_finishes() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let (tx, rx) = mpsc::channel();
    let guard = NotifyOnDrop(tx);
    core.runtime_handle().spawn(async move {
        let _guard = guard;
        std::future::pending::<()>().await;
    });

    tokio::time::timeout(Duration::from_secs(10), core.shutdown())
        .await
        .expect("shutdown hung")
        .unwrap();
    rx.recv_timeout(Duration::from_secs(1))
        .expect("task was not cancelled");
}

#[test]
fn dropping_the_core_cancels_its_tasks() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let (tx, rx) = mpsc::channel();
    let guard = NotifyOnDrop(tx);
    core.runtime_handle().spawn(async move {
        let _guard = guard;
        std::future::pending::<()>().await;
    });

    drop(core);
    rx.recv_timeout(Duration::from_secs(1))
        .expect("task was not cancelled");
}

#[tokio::test]
async fn dropping_the_core_inside_an_async_context_does_not_panic() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    drop(core);
}

#[test]
fn invalid_configuration_is_rejected() {
    let dir = TempDir::new();
    let mut config = CoreConfig::new(dir.path());
    config.event_buffer = 0;
    assert!(matches!(
        Core::start(config),
        Err(CoreError::InvalidConfig(_))
    ));
}
