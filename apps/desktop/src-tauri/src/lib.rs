#[cfg(test)]
mod acl_tests;
mod app_menu;
mod avatar;
mod bridge;
#[cfg(test)]
mod call_feed_tests;
mod commands;
mod error;
mod export;
mod feed;
mod incoming;
mod launch;
mod lifecycle;
mod limits;
mod links;
mod logging;
mod requests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod test_client;
#[cfg(test)]
mod test_signalled;
#[cfg(test)]
mod test_support;
mod tray;
mod windows;

use std::sync::Arc;

use tauri::ipc::Invoke;
use tauri::{App, Manager, Runtime};

use crate::bridge::Bridge;
use crate::commands::SharedBridge;
use crate::error::report;
use crate::export::{DialogPicker, Exporter, SharedExporter};
use crate::incoming::AppPanel;
use crate::launch::Launcher;
use crate::lifecycle::ExitGate;
use crate::links::SharedPrefill;
use crate::tray::TrayState;

pub use crate::links::DIALER_PREFILL_EVENT;

fn manage_state<R: Runtime>(app: &App<R>) {
    let handle = app.handle();
    let data_dir = match handle.path().app_data_dir() {
        Ok(dir) => Some(dir),
        Err(error) => {
            report("app data directory", &error);
            None
        }
    };
    let cache_dir = match handle.path().app_cache_dir() {
        Ok(dir) => Some(dir),
        Err(error) => {
            report("app cache directory", &error);
            None
        }
    };
    let panel = Arc::new(AppPanel::new(handle.clone()));
    let launcher = Launcher::system().with_cache_dir(cache_dir);
    app.manage::<SharedBridge>(Arc::new(Bridge::new(data_dir, launcher, panel)));
    app.manage::<SharedExporter>(Arc::new(Exporter::new(Arc::new(DialogPicker::new(
        handle.clone(),
    )))));
    app.manage(Arc::new(ExitGate::default()));
    app.manage::<SharedPrefill>(SharedPrefill::default());
}

fn setup<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle();
    if let Err(error) = tray::build(handle, TrayState::Unregistered) {
        report("tray icon unavailable", &error);
    }
    windows::create_main(handle)?;
    Ok(())
}

fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

fn invoke_handler<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        commands::core_start,
        commands::core_status,
        commands::state_subscribe,
        commands::incoming_subscribe,
        commands::tray_set_state,
        commands::window_hide_incoming,
        commands::dialer_take_prefill,
        requests::signin_discover,
        requests::signin_choose_method,
        requests::signin_answer,
        requests::signin_back,
        requests::signin_cancel,
        requests::signin_restart,
        requests::signin_skip,
        requests::session_sign_out,
        requests::session_ack_revoked,
        requests::accounts_retry,
        requests::manual_create,
        requests::manual_update,
        requests::manual_delete,
        requests::call_dial,
        requests::call_answer,
        requests::call_decline,
        requests::call_hangup,
        requests::call_hold,
        requests::call_resume,
        requests::call_set_mute,
        requests::call_dtmf,
        requests::call_transfer_blind,
        requests::call_consult_start,
        requests::call_transfer_complete,
        requests::call_consult_cancel,
        requests::call_transfer_request_accept,
        requests::call_transfer_request_reject,
        requests::call_set_dnd,
        requests::audio_select,
        export::diagnostics_export,
        requests::history_page,
        requests::history_delete,
        requests::history_clear,
        requests::history_mark_seen,
        requests::directory_search,
    ]
}

pub fn run() {
    logging::init();
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            lifecycle::on_second_instance,
        ))
        .plugin(tauri_plugin_dialog::init())
        .menu(app_menu::build)
        .on_menu_event(app_menu::on_menu_event)
        .invoke_handler(invoke_handler())
        .register_asynchronous_uri_scheme_protocol(avatar::SCHEME, avatar::serve)
        .on_window_event(lifecycle::on_window_event)
        .setup(setup)
        .build(context());
    match built {
        Ok(app) => {
            manage_state(&app);
            lifecycle::watch_signals(app.handle().clone());
            app.run(lifecycle::on_run_event);
        }
        Err(error) => {
            report("cannot start the app", &error);
            std::process::exit(1);
        }
    }
}
