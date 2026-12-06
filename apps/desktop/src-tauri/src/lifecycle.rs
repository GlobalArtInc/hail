use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

#[cfg(target_os = "macos")]
use tauri::Url;
use tauri::{AppHandle, ExitRequestApi, Manager, RunEvent, Runtime, Window, WindowEvent};

use crate::bridge::StopOutcome;
use crate::commands::SharedBridge;
use crate::error::report;
use crate::links;
use crate::windows::{self, MAIN};

pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const FORCED_EXIT_GRACE: Duration = Duration::from_secs(10);
#[cfg(unix)]
const FORCED_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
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
    let exiting = app.clone();
    request_exit(
        app,
        SHUTDOWN_TIMEOUT,
        || api.prevent_exit(),
        move || exiting.exit(code.unwrap_or(0)),
    );
}

fn request_exit<R: Runtime>(
    app: &AppHandle<R>,
    timeout: Duration,
    prevent: impl FnOnce(),
    exit: impl FnOnce() + Send + 'static,
) {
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
            prevent();
            let bridge = Arc::clone(&bridge);
            let gate = Arc::clone(&gate);
            tauri::async_runtime::spawn(async move {
                shutdown_then_exit(bridge, gate, timeout, exit).await;
            });
        }
        ExitDecision::Wait => prevent(),
        ExitDecision::Proceed => {}
    }
}

fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    close_on_exit(app, SHUTDOWN_TIMEOUT);
}

fn close_on_exit<R: Runtime>(app: &AppHandle<R>, timeout: Duration) -> StopOutcome {
    let Some(bridge) = app.try_state::<SharedBridge>() else {
        return StopOutcome::NotRunning;
    };
    let bridge = Arc::clone(&bridge);
    let outcome = tauri::async_runtime::block_on(async move { bridge.close(timeout).await });
    if !matches!(outcome, StopOutcome::NotRunning | StopOutcome::Clean) {
        report("exit", &format_args!("core shutdown ended as {outcome:?}"));
    }
    outcome
}

pub fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { code, api, .. } => on_exit_requested(app, code, &api),
        RunEvent::Exit => on_exit(app),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => windows::show_main(app),
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => links::open(app, urls.iter().map(Url::as_str)),
        _ => {}
    }
}

pub fn on_second_instance<R: Runtime>(app: &AppHandle<R>, argv: Vec<String>, _cwd: String) {
    windows::show_main(app);
    links::open_arguments(app, &argv);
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignalResponse {
    RequestExit,
    ForceExit { core_timeout: Duration },
}

#[cfg(unix)]
fn signal_response(already_requested: bool) -> SignalResponse {
    if already_requested {
        SignalResponse::ForceExit {
            core_timeout: FORCED_CLOSE_TIMEOUT,
        }
    } else {
        SignalResponse::RequestExit
    }
}

#[cfg(unix)]
async fn force_exit<R: Runtime>(app: &AppHandle<R>, core_timeout: Duration) {
    report("exit", &"forcing the exit");
    if let Some(bridge) = app.try_state::<SharedBridge>() {
        let bridge = Arc::clone(&bridge);
        let outcome = bridge.close(core_timeout).await;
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
            match signal_response(requested) {
                SignalResponse::ForceExit { core_timeout } => force_exit(&app, core_timeout).await,
                SignalResponse::RequestExit => {
                    requested = true;
                    app.exit(0);
                    let watchdog = app.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(FORCED_EXIT_GRACE).await;
                        force_exit(&watchdog, FORCED_CLOSE_TIMEOUT).await;
                    });
                }
            }
        }
    });
}

#[cfg(not(unix))]
pub fn watch_signals<R: Runtime>(_app: AppHandle<R>) {}

#[cfg(test)]
mod tests;
