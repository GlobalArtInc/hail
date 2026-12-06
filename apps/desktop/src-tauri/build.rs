const APP_COMMANDS: &[&str] = &[
    "core_start",
    "core_status",
    "tray_set_state",
    "window_show_incoming",
    "window_hide_incoming",
    "dialer_take_prefill",
];

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(APP_COMMANDS);
    let attributes = tauri_build::Attributes::new().app_manifest(manifest);
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("tauri build failed: {error:#}");
    }
}
