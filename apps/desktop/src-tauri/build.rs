const APP_COMMANDS: &[&str] = &[
    "core_start",
    "core_status",
    "state_subscribe",
    "incoming_subscribe",
    "tray_set_state",
    "window_hide_incoming",
    "dialer_take_prefill",
    "signin_discover",
    "signin_choose_method",
    "signin_answer",
    "signin_back",
    "signin_cancel",
    "signin_restart",
    "signin_skip",
    "session_sign_out",
    "session_ack_revoked",
    "accounts_retry",
    "manual_create",
    "manual_update",
    "manual_delete",
    "call_dial",
    "call_answer",
    "call_decline",
    "call_hangup",
    "call_hold",
    "call_resume",
    "call_set_mute",
    "call_dtmf",
    "call_transfer_blind",
    "call_consult_start",
    "call_transfer_complete",
    "call_consult_cancel",
    "call_transfer_request_accept",
    "call_transfer_request_reject",
    "call_set_dnd",
    "audio_select",
    "diagnostics_set_trace",
    "diagnostics_export",
    "history_page",
    "history_delete",
    "history_clear",
    "history_mark_seen",
    "directory_search",
];

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(APP_COMMANDS);
    let attributes = tauri_build::Attributes::new().app_manifest(manifest);
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("tauri build failed: {error:#}");
    }
}
