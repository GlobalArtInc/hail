use std::future::Future;
use std::sync::Arc;

use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Runtime, State, Webview};

use crate::bridge::Bridge;
use crate::error::{ErrorCode, report};
use crate::feed::{Outlet, OutletClosed};
use crate::links::{DialPrefill, SharedPrefill};
use crate::tray::{self, TrayState};
use crate::windows::{self, INCOMING, MAIN};

pub type SharedBridge = Arc<Bridge>;

struct ChannelOutlet(Channel);

impl Outlet for ChannelOutlet {
    fn send(&self, json: String) -> Result<(), OutletClosed> {
        self.0
            .send(InvokeResponseBody::Json(json))
            .map_err(|_| OutletClosed)
    }
}

pub fn require<R: Runtime>(webview: &Webview<R>, allowed: &[&str]) -> Result<(), ErrorCode> {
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

pub async fn guarded<T, F>(work: F) -> Result<T, ErrorCode>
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
) -> Result<Value, ErrorCode> {
    require(&webview, &[MAIN])?;
    let bridge = Arc::clone(&bridge);
    guarded(async move { bridge.start().await }).await
}

#[tauri::command]
pub async fn core_status<R: Runtime>(
    webview: Webview<R>,
    bridge: State<'_, SharedBridge>,
) -> Result<Value, ErrorCode> {
    require(&webview, &[MAIN])?;
    let bridge = Arc::clone(&bridge);
    guarded(async move { bridge.core_status().await }).await
}

#[tauri::command]
pub async fn state_subscribe<R: Runtime>(
    webview: Webview<R>,
    bridge: State<'_, SharedBridge>,
    on_message: Channel,
) -> Result<(), ErrorCode> {
    require(&webview, &[MAIN])?;
    let bridge = Arc::clone(&bridge);
    guarded(async move {
        bridge
            .subscribe_state(Box::new(ChannelOutlet(on_message)))
            .await
    })
    .await
}

#[tauri::command]
pub async fn incoming_subscribe<R: Runtime>(
    webview: Webview<R>,
    bridge: State<'_, SharedBridge>,
    on_message: Channel,
) -> Result<(), ErrorCode> {
    require(&webview, &[INCOMING])?;
    let bridge = Arc::clone(&bridge);
    guarded(async move {
        bridge
            .subscribe_incoming(Box::new(ChannelOutlet(on_message)))
            .await
    })
    .await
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
mod tests;
