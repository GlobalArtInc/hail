use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use tauri::{AppHandle, ExitRequestApi, Manager, RunEvent, Runtime, Window, WindowEvent};

use crate::bridge::StopOutcome;
use crate::commands::SharedBridge;
use crate::error::report;
use crate::windows::{self, MAIN};

pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const FORCED_EXIT_GRACE: Duration = Duration::from_secs(10);
#[cfg(unix)]
const FORCED_EXIT_CODE: i32 = 1;

const RUNNING: u8 = 0;
const STOPPING: u8 = 1;
const STOPPED: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitDecision {
    BeginShutdown,
    Wait,
    Proceed,
}

#[derive(Default)]
pub struct ExitGate(AtomicU8);

impl ExitGate {
    pub fn on_request(&self) -> ExitDecision {
        match self
            .0
            .compare_exchange(RUNNING, STOPPING, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => ExitDecision::BeginShutdown,
            Err(STOPPING) => ExitDecision::Wait,
            Err(_) => ExitDecision::Proceed,
        }
    }

    fn finish(&self) {
        self.0.store(STOPPED, Ordering::SeqCst);
    }
}

pub async fn shutdown_then_exit(
    bridge: SharedBridge,
    gate: Arc<ExitGate>,
    timeout: Duration,
    exit: impl FnOnce(),
) -> StopOutcome {
    let outcome = match tokio::spawn(async move { bridge.close(timeout).await }).await {
        Ok(outcome) => outcome,
        Err(error) => {
            report("core shutdown task failed", &error);
            StopOutcome::Failed
        }
    };
    gate.finish();
    exit();
    outcome
}

fn on_exit_requested<R: Runtime>(app: &AppHandle<R>, code: Option<i32>, api: &ExitRequestApi) {
    let (Some(bridge), Some(gate)) = (
        app.try_state::<SharedBridge>(),
        app.try_state::<Arc<ExitGate>>(),
    ) else {
        report(
            "exit",
            &"the app state is missing; exiting without a core shutdown",
        );
        return;
    };
    match gate.on_request() {
        ExitDecision::BeginShutdown => {
            api.prevent_exit();
            let bridge = Arc::clone(&bridge);
            let gate = Arc::clone(&gate);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let exit_code = code.unwrap_or(0);
                shutdown_then_exit(bridge, gate, SHUTDOWN_TIMEOUT, move || app.exit(exit_code))
                    .await;
            });
        }
        ExitDecision::Wait => api.prevent_exit(),
        ExitDecision::Proceed => {}
    }
}

fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    let Some(bridge) = app.try_state::<SharedBridge>() else {
        return;
    };
    let bridge = Arc::clone(&bridge);
    let outcome =
        tauri::async_runtime::block_on(async move { bridge.close(SHUTDOWN_TIMEOUT).await });
    if !matches!(outcome, StopOutcome::NotRunning | StopOutcome::Clean) {
        report("exit", &format_args!("core shutdown ended as {outcome:?}"));
    }
}

pub fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { code, api, .. } => on_exit_requested(app, code, &api),
        RunEvent::Exit => on_exit(app),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => windows::show_main(app),
        _ => {}
    }
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        if let Err(error) = window.hide() {
            report("hide main window", &error);
        }
    }
}

#[cfg(unix)]
async fn force_exit<R: Runtime>(app: &AppHandle<R>) {
    report("exit", &"the app did not exit in time; forcing the exit");
    if let Some(bridge) = app.try_state::<SharedBridge>() {
        let bridge = Arc::clone(&bridge);
        let outcome = bridge.close(SHUTDOWN_TIMEOUT).await;
        if !matches!(outcome, StopOutcome::NotRunning | StopOutcome::Clean) {
            report("exit", &format_args!("core shutdown ended as {outcome:?}"));
        }
    }
    tauri_plugin_single_instance::destroy(app);
    std::process::exit(FORCED_EXIT_CODE);
}

#[cfg(unix)]
pub fn watch_signals<R: Runtime>(app: AppHandle<R>) {
    use tokio::signal::unix::{SignalKind, signal};

    tauri::async_runtime::spawn(async move {
        let (mut terminate, mut interrupt, mut hangup) = match (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::hangup()),
        ) {
            (Ok(terminate), Ok(interrupt), Ok(hangup)) => (terminate, interrupt, hangup),
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
                report("signal handlers", &error);
                return;
            }
        };
        let mut requested = false;
        loop {
            tokio::select! {
                Some(()) = terminate.recv() => {}
                Some(()) = interrupt.recv() => {}
                Some(()) = hangup.recv() => {}
                else => return,
            }
            if requested {
                force_exit(&app).await;
            }
            requested = true;
            app.exit(0);
            let watchdog = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(FORCED_EXIT_GRACE).await;
                force_exit(&watchdog).await;
            });
        }
    });
}

#[cfg(not(unix))]
pub fn watch_signals<R: Runtime>(_app: AppHandle<R>) {}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::bridge::{Bridge, CoreEventPayload, CoreStatus, EventSink};

    struct NullSink;

    impl EventSink for NullSink {
        fn emit(&self, _event: CoreEventPayload) {}
    }

    struct ScratchDir(PathBuf);

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn quitting_shuts_the_core_down_before_the_process_exits() {
        let dir = ScratchDir(
            std::env::temp_dir().join(format!("hail-desktop-lifecycle-{}", std::process::id())),
        );
        let bridge: SharedBridge = Arc::new(Bridge::new(Some(dir.0.clone()), Arc::new(NullSink)));
        let gate = Arc::new(ExitGate::default());
        bridge.start().await.unwrap();
        assert!(dir.0.join("hail.db-wal").exists());
        assert_eq!(gate.on_request(), ExitDecision::BeginShutdown);

        let exits = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&exits);
        let watched = Arc::clone(&bridge);
        let outcome = shutdown_then_exit(
            Arc::clone(&bridge),
            Arc::clone(&gate),
            SHUTDOWN_TIMEOUT,
            move || {
                assert_eq!(watched.status().status, CoreStatus::Stopped);
                observed.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await;

        assert_eq!(outcome, StopOutcome::Clean);
        assert_eq!(exits.load(Ordering::SeqCst), 1);
        assert!(!dir.0.join("hail.db-wal").exists());
        assert_eq!(gate.on_request(), ExitDecision::Proceed);
        assert!(bridge.start().await.is_err());
    }
}
