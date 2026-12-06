use std::future::Future;
use std::sync::Arc;

use tauri::{AppHandle, Runtime, State, Webview};

use crate::bridge::{Bridge, StatusPayload};
use crate::error::{ErrorCode, report};
use crate::links::{DialPrefill, SharedPrefill};
use crate::tray::{self, TrayState};
use crate::windows::{self, INCOMING, MAIN};

pub type SharedBridge = Arc<Bridge>;

fn require<R: Runtime>(webview: &Webview<R>, allowed: &[&str]) -> Result<(), ErrorCode> {
    if allowed.contains(&webview.label()) {
        Ok(())
    } else {
        report(
            "command refused",
            &format_args!("window {} is not allowed", webview.label()),
        );
        Err(ErrorCode::Forbidden)
    }
}

async fn guarded<T, F>(work: F) -> Result<T, ErrorCode>
where
    T: Send + 'static,
    F: Future<Output = Result<T, ErrorCode>> + Send + 'static,
{
    match tauri::async_runtime::spawn(work).await {
        Ok(result) => result,
        Err(error) => {
            report("command task failed", &error);
            Err(ErrorCode::Failed)
        }
    }
}

#[tauri::command]
pub async fn core_start<R: Runtime>(
    webview: Webview<R>,
    bridge: State<'_, SharedBridge>,
) -> Result<StatusPayload, ErrorCode> {
    require(&webview, &[MAIN])?;
    let bridge = Arc::clone(&bridge);
    guarded(async move { bridge.start().await }).await
}

#[tauri::command]
pub async fn core_status<R: Runtime>(
    webview: Webview<R>,
    bridge: State<'_, SharedBridge>,
) -> Result<StatusPayload, ErrorCode> {
    require(&webview, &[MAIN])?;
    Ok(bridge.status())
}

#[tauri::command]
pub async fn tray_set_state<R: Runtime>(
    webview: Webview<R>,
    app: AppHandle<R>,
    state: String,
) -> Result<(), ErrorCode> {
    require(&webview, &[MAIN])?;
    let state = TrayState::parse(&state).ok_or(ErrorCode::InvalidArgument)?;
    guarded(async move { tray::set_state(&app, state) }).await
}

#[tauri::command]
pub async fn window_show_incoming<R: Runtime>(
    webview: Webview<R>,
    app: AppHandle<R>,
) -> Result<(), ErrorCode> {
    require(&webview, &[MAIN])?;
    guarded(async move {
        windows::show_incoming(&app).map_err(|error| {
            report("show incoming window", &error);
            ErrorCode::Failed
        })
    })
    .await
}

#[tauri::command]
pub async fn window_hide_incoming<R: Runtime>(
    webview: Webview<R>,
    app: AppHandle<R>,
) -> Result<(), ErrorCode> {
    require(&webview, &[MAIN, INCOMING])?;
    guarded(async move {
        windows::hide_incoming(&app).map_err(|error| {
            report("hide incoming window", &error);
            ErrorCode::Failed
        })
    })
    .await
}

#[tauri::command]
pub async fn dialer_take_prefill<R: Runtime>(
    webview: Webview<R>,
    pending: State<'_, SharedPrefill>,
) -> Result<Option<DialPrefill>, ErrorCode> {
    require(&webview, &[MAIN])?;
    Ok(pending.take())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::json;
    use tauri::Manager;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    use super::SharedBridge;
    use crate::bridge::{Bridge, CoreStatus, StopOutcome};
    use crate::test_support::{NullSink, ScratchDir, invoke, window};
    use crate::windows::{INCOMING, MAIN};

    const STOP: Duration = Duration::from_secs(5);

    #[test]
    fn commands_check_the_window_label_even_without_an_acl() {
        let dir = ScratchDir::new("commands");
        let bridge: SharedBridge = Arc::new(Bridge::new(
            Some(dir.path().to_path_buf()),
            Arc::new(NullSink),
        ));
        let app = mock_builder()
            .invoke_handler(crate::invoke_handler())
            .build(mock_context(noop_assets()))
            .expect("mock app");
        app.manage(Arc::clone(&bridge));

        for label in [INCOMING, "rogue"] {
            let window = window(&app, label);
            for (command, body) in [
                ("core_start", json!({})),
                ("tray_set_state", json!({"state": "offline"})),
            ] {
                assert_eq!(
                    invoke(&window, command, body),
                    Err(json!("forbidden")),
                    "{label} {command}"
                );
            }
        }
        assert_eq!(bridge.status().status, CoreStatus::Stopped);

        let main = window(&app, MAIN);
        assert_eq!(
            invoke(&main, "core_start", json!({})),
            Ok(json!({"status": "running", "dataDirReady": true}))
        );
        assert_eq!(
            invoke(&main, "tray_set_state", json!({"state": "offline"})),
            Err(json!("failed"))
        );
        assert_eq!(
            tauri::async_runtime::block_on(bridge.close(STOP)),
            StopOutcome::Clean
        );
    }
}
