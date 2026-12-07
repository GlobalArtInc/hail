use std::sync::Arc;

use hail_client::Request;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::ipc::{InvokeBody, Request as Invocation};
use tauri::{Runtime, State, Webview};

use crate::bridge::Bridge;
use crate::commands::{SharedBridge, guarded, require};
use crate::error::{ErrorCode, report};
use crate::limits::{self, Check};
use crate::windows::{INCOMING, MAIN};

pub struct Route {
    pub command: &'static str,
    pub windows: &'static [&'static str],
    pub check: Check,
}

macro_rules! routes {
    ($($command:ident: [$($window:ident),+] $check:path;)+) => {
        #[cfg(test)]
        pub const ROUTES: &[Route] = &[$(Route {
            command: stringify!($command),
            windows: &[$($window),+],
            check: $check,
        }),+];

        $(
            #[tauri::command]
            pub async fn $command<R: Runtime>(
                webview: Webview<R>,
                bridge: State<'_, SharedBridge>,
                invocation: Invocation<'_>,
            ) -> Result<Value, ErrorCode> {
                let route = Route {
                    command: stringify!($command),
                    windows: &[$($window),+],
                    check: $check,
                };
                forward(&webview, &bridge, &route, invocation.body()).await
            }
        )+
    };
}

routes! {
    signin_discover: [MAIN] limits::address;
    signin_choose_method: [MAIN] limits::none;
    signin_answer: [MAIN] limits::answer;
    signin_back: [MAIN] limits::none;
    signin_cancel: [MAIN] limits::none;
    signin_restart: [MAIN] limits::none;
    signin_skip: [MAIN] limits::none;
    session_sign_out: [MAIN] limits::none;
    session_ack_revoked: [MAIN] limits::none;
    accounts_retry: [MAIN] limits::none;
    manual_create: [MAIN] limits::manual;
    manual_update: [MAIN] limits::manual_update;
    manual_delete: [MAIN] limits::none;
    call_dial: [MAIN] limits::target;
    call_answer: [MAIN, INCOMING] limits::none;
    call_decline: [MAIN, INCOMING] limits::none;
    call_hangup: [MAIN] limits::none;
    call_hold: [MAIN] limits::none;
    call_resume: [MAIN] limits::none;
    call_set_mute: [MAIN] limits::none;
    call_dtmf: [MAIN] limits::dtmf;
    call_transfer_blind: [MAIN] limits::target;
    call_consult_start: [MAIN] limits::target;
    call_transfer_complete: [MAIN] limits::none;
    call_consult_cancel: [MAIN] limits::none;
    call_transfer_request_accept: [MAIN] limits::none;
    call_transfer_request_reject: [MAIN] limits::none;
    call_set_dnd: [MAIN] limits::none;
    audio_select: [MAIN] limits::device;
    diagnostics_set_trace: [MAIN] limits::none;
    diagnostics_export: [MAIN] limits::none;
    history_page: [MAIN] limits::history_page;
    history_delete: [MAIN] limits::none;
    history_clear: [MAIN] limits::none;
    history_mark_seen: [MAIN] limits::none;
    directory_search: [MAIN] limits::directory_search;
}

pub fn parse(route: &Route, args: &Value) -> Result<Request, ErrorCode> {
    limits::bounded(args)?;
    (route.check)(args)?;
    Request::deserialize(json!({ "cmd": route.command, "args": args })).map_err(|_| {
        report(
            "command refused",
            &format_args!("{} got arguments of the wrong shape", route.command),
        );
        ErrorCode::InvalidArgument
    })
}

pub async fn answerable(bridge: &Bridge, request: &Request) -> Result<(), ErrorCode> {
    let (Request::CallAnswer(call) | Request::CallDecline(call)) = request else {
        return Err(ErrorCode::Forbidden);
    };
    if bridge.ringing(&call.call_id).await? {
        Ok(())
    } else {
        Err(ErrorCode::NotFound)
    }
}

async fn forward<R: Runtime>(
    webview: &Webview<R>,
    bridge: &SharedBridge,
    route: &Route,
    body: &InvokeBody,
) -> Result<Value, ErrorCode> {
    require(webview, route.windows)?;
    let InvokeBody::Json(args) = body else {
        return Err(ErrorCode::InvalidArgument);
    };
    let request = parse(route, args)?;
    let from_incoming = webview.label() == INCOMING;
    let bridge = Arc::clone(bridge);
    guarded(async move {
        if from_incoming {
            answerable(&bridge, &request).await?;
        }
        bridge.execute(request).await
    })
    .await
}

#[cfg(test)]
mod signin_tests;
#[cfg(test)]
mod tests;
