use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant as StdInstant};

use hail_core::secrets::{SecretStoreChoice, UnknownSecretStore};
use serde_json::json;

use super::*;
use crate::test_client::{
    self, RecordingPanel, gated, launcher_with, manual_create, recorder, select,
};
use crate::test_support::ScratchDir;

const STOP: Duration = Duration::from_secs(5);
const STUCK_LIMIT: Duration = Duration::from_secs(10);

fn running() -> Value {
    json!({ "status": "running", "dataDirReady": true })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_start_reuses_the_running_client() {
    let dir = ScratchDir::new("idempotent");
    let bridge = test_client::bridge(&dir);

    let (first, second) = tokio::join!(bridge.start(), bridge.start());
    assert_eq!(first, Ok(running()));
    assert_eq!(second, Ok(running()));
    assert_eq!(bridge.start().await, Ok(running()));
    assert_eq!(bridge.core_status().await, Ok(running()));
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_shuts_the_client_down_and_releases_the_database() {
    let dir = ScratchDir::new("shutdown");
    let bridge = test_client::bridge(&dir);

    bridge.start().await.unwrap();
    bridge.execute(manual_create()).await.unwrap();
    assert!(dir.path().join("hail.db-wal").exists());

    let began = StdInstant::now();
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
    assert!(began.elapsed() < STOP);
    assert!(!dir.path().join("hail.db-wal").exists());
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
    assert_eq!(
        bridge.execute(select("headset")).await,
        Err(ErrorCode::Unavailable)
    );
    assert_eq!(bridge.stop(STOP).await, StopOutcome::NotRunning);
    assert_eq!(bridge.start().await, Ok(running()));
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_bridge_refuses_to_start_again() {
    let dir = ScratchDir::new("closed");
    let bridge = test_client::bridge(&dir);

    bridge.start().await.unwrap();
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);
    assert_eq!(bridge.start().await, Err(ErrorCode::Stopping));
    assert_eq!(bridge.stop(STOP).await, StopOutcome::NotRunning);
    assert_eq!(bridge.start().await, Err(ErrorCode::Stopping));
    assert_eq!(
        bridge.execute(select("headset")).await,
        Err(ErrorCode::Stopping)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_start_reports_a_code_and_can_be_retried() {
    let dir = ScratchDir::new("retry");
    let bridge = test_client::bridge(&dir);
    std::fs::write(dir.path(), b"not a directory").unwrap();

    assert_eq!(bridge.start().await, Err(ErrorCode::Failed));
    assert_eq!(
        bridge.status(),
        StatusPayload {
            status: CoreStatus::Failed,
            data_dir_ready: false
        }
    );

    std::fs::remove_file(dir.path()).unwrap();
    assert_eq!(bridge.start().await, Ok(running()));
    assert_eq!(bridge.stop(STOP).await, StopOutcome::Clean);
}

#[tokio::test]
async fn requests_before_a_start_are_unavailable() {
    let bridge = Bridge::new(
        None,
        test_client::launcher(),
        Arc::new(RecordingPanel::default()),
    );
    assert_eq!(
        bridge.core_status().await,
        Ok(json!({ "status": "stopped", "dataDirReady": false }))
    );
    assert_eq!(
        bridge.execute(select("headset")).await,
        Err(ErrorCode::Unavailable)
    );
    let (outlet, _) = recorder();
    assert_eq!(
        bridge.subscribe_state(outlet).await,
        Err(ErrorCode::Unavailable)
    );
    assert_eq!(bridge.ringing("1").await, Err(ErrorCode::Unavailable));

    assert_eq!(bridge.start().await, Err(ErrorCode::Failed));
    assert_eq!(bridge.status().status, CoreStatus::Failed);
}

fn memory() -> Result<SecretStoreChoice, UnknownSecretStore> {
    Ok(SecretStoreChoice::Memory)
}

fn misspelt() -> Result<SecretStoreChoice, UnknownSecretStore> {
    "memroy".parse()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_front_end_secret_store_choice_reaches_the_client() {
    let dir = ScratchDir::new("store-choice");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let bridge = Bridge::new(
        Some(dir.path().to_path_buf()),
        launcher_with(memory, Arc::clone(&seen)),
        Arc::new(RecordingPanel::default()),
    );
    bridge.start().await.unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![SecretStoreChoice::Memory]);
    assert_eq!(bridge.close(STOP).await, StopOutcome::Clean);

    let refused = Arc::new(Mutex::new(Vec::new()));
    let bridge = Bridge::new(
        Some(dir.path().to_path_buf()),
        launcher_with(misspelt, Arc::clone(&refused)),
        Arc::new(RecordingPanel::default()),
    );
    assert_eq!(bridge.start().await, Err(ErrorCode::Failed));
    assert!(refused.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_gives_up_on_a_stuck_window_within_the_timeout() {
    let dir = ScratchDir::new("stuck");
    let bridge = test_client::bridge(&dir);
    bridge.start().await.unwrap();
    let (outlet, open) = gated();
    let subscribing = {
        let bridge = Arc::clone(&bridge);
        tokio::spawn(async move { bridge.subscribe_state(outlet).await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;

    let began = StdInstant::now();
    let outcome = tokio::time::timeout(STUCK_LIMIT, bridge.close(Duration::from_millis(300)))
        .await
        .expect("close must give up on its own");
    let elapsed = began.elapsed();
    open.send(()).unwrap();

    assert_eq!(outcome, StopOutcome::TimedOut);
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
    assert!(!dir.path().join("hail.db-wal").exists());
    assert!(subscribing.await.is_ok());
}

#[test]
fn the_status_payload_matches_the_frontend_contract() {
    assert_eq!(
        serde_json::to_string(&StatusPayload {
            status: CoreStatus::Starting,
            data_dir_ready: false
        })
        .unwrap(),
        r#"{"status":"starting","dataDirReady":false}"#
    );
}
