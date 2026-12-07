use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc;
use std::time::Instant;

use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, WebviewWindowBuilder};

use super::*;
use crate::bridge::CoreStatus;
use crate::error::ErrorCode;
use crate::test_client::{self, gated, manual_create};
use crate::test_support::{ScratchDir, run_mock_app};

const EXIT_LIMIT: Duration = Duration::from_secs(10);

fn app_with(bridge: &SharedBridge) -> App<MockRuntime> {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    app.manage(Arc::clone(bridge));
    app.manage(Arc::new(ExitGate::default()));
    app
}

fn running_bridge(dir: &ScratchDir) -> SharedBridge {
    let bridge = test_client::bridge(dir);
    tauri::async_runtime::block_on(async {
        bridge.start().await.expect("core start");
        bridge
            .execute(manual_create())
            .await
            .expect("manual account");
    });
    assert!(dir.path().join("hail.db-wal").exists());
    bridge
}

#[test]
fn only_the_first_exit_request_starts_a_shutdown() {
    let gate = ExitGate::default();
    assert_eq!(gate.on_request(), ExitDecision::BeginShutdown);
    assert_eq!(gate.on_request(), ExitDecision::Wait);
    assert_eq!(gate.on_request(), ExitDecision::Wait);
    gate.finish();
    assert_eq!(gate.on_request(), ExitDecision::Proceed);
}

#[test]
fn an_exit_request_stops_the_core_before_the_app_exits() {
    let dir = ScratchDir::new("exit-request");
    let bridge = running_bridge(&dir);
    let app = app_with(&bridge);
    let prevented = AtomicUsize::new(0);
    let (exited, exits) = mpsc::channel();
    let watched = Arc::clone(&bridge);

    request_exit(
        app.handle(),
        SHUTDOWN_TIMEOUT,
        || {
            prevented.fetch_add(1, Ordering::SeqCst);
        },
        move || exited.send(watched.status().status).expect("exit report"),
    );

    assert_eq!(exits.recv_timeout(EXIT_LIMIT), Ok(CoreStatus::Stopped));
    assert_eq!(prevented.load(Ordering::SeqCst), 1);
    assert!(!dir.path().join("hail.db-wal").exists());
    request_exit(
        app.handle(),
        SHUTDOWN_TIMEOUT,
        || {
            prevented.fetch_add(1, Ordering::SeqCst);
        },
        || {},
    );
    assert_eq!(prevented.load(Ordering::SeqCst), 1);
    assert_eq!(
        tauri::async_runtime::block_on(bridge.start()),
        Err(ErrorCode::Stopping)
    );
}

#[test]
fn an_exit_request_gives_up_on_a_stuck_core_after_its_timeout() {
    let dir = ScratchDir::new("exit-stuck");
    let bridge = running_bridge(&dir);
    let (outlet, open) = gated();
    let stuck = Arc::clone(&bridge);
    let subscribing =
        tauri::async_runtime::spawn(async move { stuck.subscribe_state(outlet).await });
    std::thread::sleep(Duration::from_millis(200));
    let app = app_with(&bridge);
    let (exited, exits) = mpsc::channel();

    let began = Instant::now();
    request_exit(
        app.handle(),
        Duration::from_millis(200),
        || {},
        move || exited.send(()).expect("exit report"),
    );
    let waited = exits.recv_timeout(EXIT_LIMIT);
    let elapsed = began.elapsed();
    open.send(()).expect("open the gate");

    assert_eq!(waited, Ok(()));
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    assert!(tauri::async_runtime::block_on(subscribing).is_ok());
}

#[test]
fn the_final_exit_closes_the_core_and_a_second_close_is_a_no_op() {
    let dir = ScratchDir::new("exit-final");
    let bridge = running_bridge(&dir);
    let app = app_with(&bridge);

    assert_eq!(
        close_on_exit(app.handle(), SHUTDOWN_TIMEOUT),
        StopOutcome::Clean
    );
    assert_eq!(bridge.status().status, CoreStatus::Stopped);
    assert!(!dir.path().join("hail.db-wal").exists());

    let began = Instant::now();
    assert_eq!(
        close_on_exit(app.handle(), SHUTDOWN_TIMEOUT),
        StopOutcome::NotRunning
    );
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[cfg(unix)]
#[test]
fn a_second_signal_forces_the_exit_without_the_full_shutdown_wait() {
    assert_eq!(signal_response(false), SignalResponse::RequestExit);
    let SignalResponse::ForceExit { core_timeout } = signal_response(true) else {
        panic!("a second signal must force the exit");
    };
    assert!(core_timeout <= Duration::from_secs(1), "{core_timeout:?}");
    assert!(SHUTDOWN_TIMEOUT + core_timeout < FORCED_EXIT_GRACE);
}

#[test]
fn closing_the_main_window_hides_it_instead() {
    let survived = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&survived);
    run_mock_app(move |app, event| match event {
        RunEvent::Ready => {
            let main = WebviewWindowBuilder::new(app, MAIN, Default::default())
                .build()
                .expect("main window");
            main.close().expect("close main window");
        }
        RunEvent::WindowEvent { label, event, .. } => {
            if let Some(window) = app.get_webview_window(label) {
                on_window_event(&window.as_ref().window(), event);
            }
        }
        RunEvent::MainEventsCleared if !seen.swap(true, Ordering::SeqCst) => {
            app.get_webview_window(MAIN)
                .expect("main window")
                .destroy()
                .expect("destroy main window");
        }
        _ => {}
    })
    .expect("destroying the main window ends the mock app");
    assert!(survived.load(Ordering::SeqCst));
}
